//! The library views as lists: which are (`settings.library_lists`), and what
//! their toolbars change about them.

use nokkvi_data::types::library_lists::LibraryList;
use tracing::debug;

use crate::{
    Nokkvi,
    widgets::{list_layout::ListShape, list_view::list_metrics},
};

impl Nokkvi {
    /// How `view` is drawn as a list, `None` while it shows slots: what its
    /// `ListTarget::shape` says. `albums`: neighbours from one album stand
    /// under a header.
    #[allow(
        dead_code,
        reason = "each view's list calls it, one after another; the last one removes this line"
    )]
    pub(crate) fn list_shape(&self, view: LibraryList, albums: bool) -> Option<ListShape> {
        self.settings.library_lists.has(view).then(|| ListShape {
            albums,
            metrics: list_metrics(
                self.list_scale(),
                self.settings.list_row_height,
                self.settings.list_spacing,
            ),
        })
    }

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
