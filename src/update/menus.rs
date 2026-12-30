//! Open-menu state handler.
//!
//! Single source of truth for which overlay menu is open across the app
//! (hamburger, player-bar kebab, view-header checkbox dropdown, right-click
//! context menu). Replacing the value implicitly closes any previously open
//! menu, which is what enforces mutual exclusion.

use iced::Task;
use nokkvi_data::types::library_lists::LibraryList;

use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, Message, OpenMenu},
};

impl Nokkvi {
    /// Set (or clear) the currently open overlay menu.
    ///
    /// Pass `Some(open_menu)` to open a menu — any previously open menu is
    /// closed automatically. Pass `None` to close whatever is open.
    ///
    /// A row of a toolbar's "more" menu that opens a menu of its own opens it
    /// at the "more" button, and the "more" menu sends its own close right
    /// after the row's message (an action menu closes on a pick). That one
    /// close is the hand-over's and is dropped, so the row's menu stays up.
    pub fn handle_set_open_menu(&mut self, next: Option<OpenMenu>) -> Task<Message> {
        let handed_over = std::mem::take(&mut self.menu_handed_over);
        match (&self.open_menu, next) {
            (
                Some(OpenMenu::ToolbarMore {
                    view,
                    trigger_bounds,
                }),
                Some(menu),
            ) if menu.hangs_from(*trigger_bounds) => {
                self.menu_handed_over = true;
                self.menu_from_more = Some((*view, *trigger_bounds));
                self.open_menu = Some(menu);
            }
            (_, None) if handed_over => {}
            (_, next) => self.open_menu = next,
        }
        self.open_day_picker()
    }

    /// Close a menu whose button has left the place it hung from. Runs after
    /// every message, because a button goes by routes all over the app: the
    /// playing playlist by any play that replaces the queue (the CLI's and an
    /// MPRIS client's included), the library picker by whatever changes the
    /// panes or the main pane's view, a line's "more" button (and a menu
    /// handed over from it) by whatever unfolds the line (the playlist's name
    /// leaving it, the library picker leaving it after a library change), the
    /// view button by whatever takes One Strip's line or the setting away.
    /// Left open in state, the menu would come back up by itself with the
    /// next button.
    pub(crate) fn settle_open_menu(&mut self) {
        let from_more = |menu: &OpenMenu| {
            self.menu_from_more
                .is_some_and(|(view, at)| menu.hangs_from(at) && !self.line_tools_folded(view))
        };
        let left = match &self.open_menu {
            Some(menu @ OpenMenu::QueuePlaylist { .. }) => {
                self.active_playlist_info.is_none() || from_more(menu)
            }
            Some(OpenMenu::LibrarySelector { host, .. }) => !self.draws_library_picker(*host),
            Some(OpenMenu::ToolbarMore { view, .. }) => !self.line_tools_folded(*view),
            // Radios have this menu in a list alone, which a config reload
            // can end.
            Some(OpenMenu::CheckboxDropdown {
                view: View::Radios, ..
            }) if !self.settings.library_lists.has(LibraryList::Radios) => true,
            // Rows of the "more" menu, opened at its button.
            Some(
                menu @ (OpenMenu::CheckboxDropdown { .. }
                | OpenMenu::Days { .. }
                | OpenMenu::PlaylistsCreate { .. }
                | OpenMenu::QueueSync { .. }),
            ) => from_more(menu),
            // The view button goes with the line, the setting or its last
            // row (a tab hidden by a config reload).
            Some(OpenMenu::NavViews { .. }) => !self.view_menu_stands(),
            // The view button took the tabs' and Harbour's place.
            Some(OpenMenu::Context {
                id: ContextMenuId::NavTab(_),
                ..
            }) => self.draws_view_button(),
            // Their buttons never leave while their menu is open.
            Some(
                OpenMenu::Hamburger
                | OpenMenu::NavPaneMenu
                | OpenMenu::PlayerModes
                | OpenMenu::CheckboxDropdownSimilar { .. }
                | OpenMenu::CheckboxDropdownPreview { .. }
                | OpenMenu::Context { .. },
            )
            | None => false,
        };
        if left {
            self.open_menu = None;
        }
    }
}
