//! The library views as lists: which are (`settings.library_lists`), and what
//! their toolbars change about them.

use nokkvi_data::types::library_lists::LibraryList;
use tracing::debug;

use crate::Nokkvi;

impl Nokkvi {
    /// Draw `view` as a list, or in slots, and persist the choice: its layout
    /// button, or its badge of Show as a List.
    pub(crate) fn show_as_list(&mut self, view: LibraryList, list: bool) {
        if self.settings.library_lists.has(view) == list {
            return;
        }
        debug!(" [LIST] {view:?} as a list: {list}");
        self.settings.library_lists.set(view, list);
        // The badges of Show as a List read the same set.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        let lists = self.settings.library_lists.clone();
        self.shell_spawn("persist_library_lists", move |shell| async move {
            shell.settings().set_library_lists(lists).await
        });
    }
}
