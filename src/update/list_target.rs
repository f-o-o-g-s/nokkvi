//! The pixel-scrolled list, once for every view that can show its rows as one
//! (`SlotListView::list`): a layout kept in step with the rows, the wheel and
//! the scrollbar, and what a scroll brings on screen. What differs from view
//! to view is its [`ListTarget`].

use iced::Task;

use crate::{
    Nokkvi, View,
    app_message::Message,
    widgets::{
        SlotListPageMessage, SlotListPageState,
        list_layout::{ListItem, ListLayout, ListMetrics},
        list_view::{groups_albums, list_metrics},
        slot_list_view::ListSource,
    },
};

/// How a view draws its rows as a list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ListShape {
    pub(crate) metrics: ListMetrics,
    /// Neighbours from one album go under a header.
    pub(crate) albums: bool,
}

/// One view's side of the list, for the shared handlers below. All functions
/// are associated (no `&self`), as `LoaderTarget`'s are.
pub(crate) trait ListTarget {
    /// The view the rows belong to, `None` for the Similar tab
    /// (`current_target_view`'s terms).
    const VIEW: Option<View>;

    fn common(app: &Nokkvi) -> &SlotListPageState;
    fn common_mut(app: &mut Nokkvi) -> &mut SlotListPageState;

    /// How the rows are drawn; `None` while the view shows slots.
    fn shape(app: &Nokkvi) -> Option<ListShape>;

    /// A number that changes whenever the rows may have, and is never used
    /// twice. The layout is built again when it moves.
    fn revision(app: &Nokkvi) -> u64;

    /// Every row the view shows, in order: `items[i]` is the row at slot-list
    /// index `i`. Asked for only when the layout is to be built again.
    fn items(app: &Nokkvi) -> Vec<ListItem<'_>>;

    /// Fetch what the rows now on screen need.
    fn on_show(app: &mut Nokkvi) -> Task<Message>;
}

pub(crate) struct QueueTarget;

impl ListTarget for QueueTarget {
    const VIEW: Option<View> = Some(View::Queue);

    fn common(app: &Nokkvi) -> &SlotListPageState {
        &app.queue_page.common
    }

    fn common_mut(app: &mut Nokkvi) -> &mut SlotListPageState {
        &mut app.queue_page.common
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        Some(ListShape {
            albums: groups_albums(app.settings.queue_layout)?,
            metrics: list_metrics(
                app.list_scale(),
                app.settings.list_row_height,
                app.settings.list_spacing,
            ),
        })
    }

    fn revision(app: &Nokkvi) -> u64 {
        app.library.queue_songs.revision()
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        app.filter_queue_songs()
            .iter()
            .map(|song| ListItem {
                key: song.entry_id,
                album_id: &song.album_id,
                disc: song.disc,
                seconds: song.duration_seconds,
                plays: song.play_count.unwrap_or(0),
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        app.load_queue_viewport_artwork()
    }
}

impl Nokkvi {
    /// Screen pixels to one of the window's own: a list's rows and scroll are
    /// whole ones.
    pub(crate) fn list_scale(&self) -> f32 {
        self.ui_scale() * self.window.scale_factor
    }

    /// Bring a view's list in line with its rows, its search and how they are
    /// drawn, in a window `height` tall. The rows are walked only when one of
    /// those changed, so this stays O(1) on the messages a moving pointer
    /// sends.
    pub(crate) fn sync_list<T: ListTarget>(&mut self, height: f32) {
        let Some(ListShape { metrics, albums }) = T::shape(self) else {
            T::common_mut(self).slot_list.show_slots();
            return;
        };
        let common = T::common(self);
        let source = ListSource {
            revision: T::revision(self),
            search: common.search_query.clone(),
            metrics,
            grouped: albums,
        };
        let layout = if common.slot_list.list_is_current(&source) {
            None
        } else {
            let layout = ListLayout::new(&T::items(self), metrics, albums);
            Some((source, layout))
        };
        T::common_mut(self).slot_list.show_list(height, layout);
    }

    /// The wheel or the scrollbar moved a list; `None` for any other message.
    /// It moves no cursor and changes no row, and a touchpad sends a burst of
    /// these, so a view's handler never sees them. The end of the update asks
    /// for what the rows it brought on screen need ([`Self::list_shows_more`]).
    pub(crate) fn scroll_list<T: ListTarget>(
        &mut self,
        message: &SlotListPageMessage,
    ) -> Option<Task<Message>> {
        let list = &mut T::common_mut(self).slot_list;
        let sought = match message {
            SlotListPageMessage::ScrollListBy(pixels) => {
                list.scroll_list_by(*pixels);
                false
            }
            SlotListPageMessage::ScrollListTo(fraction) => {
                list.seek_list(*fraction);
                true
            }
            _ => return None,
        };
        list.record_scroll();
        if sought {
            list.covers_wait_for_the_seek();
        }
        let fade = T::VIEW.map(|view| self.scrollbar_fade_timer(view));
        let settle = T::VIEW
            .filter(|_| sought)
            .map(|view| self.seek_settled_timer(view));
        Some(Task::batch(fade.into_iter().chain(settle)))
    }

    /// Fetch what the rows a list now shows need, if the update just run
    /// changed them. The handlers plan their own fetches before the layout and
    /// the scroll they caused are in place ([`Self::sync_list`]).
    /// A roulette spin moves the rows every frame and paces its own fetches;
    /// the rows it stops on are fetched here once it is over.
    pub(crate) fn list_shows_more<T: ListTarget>(&mut self) -> Option<Task<Message>> {
        let spins = (self.roulette.as_ref()).is_some_and(|spin| Some(spin.view) == T::VIEW);
        if spins || !self.list_on_screen(T::VIEW) {
            return None;
        }
        T::common_mut(self)
            .slot_list
            .list_rows_changed()
            .then(|| T::on_show(self))
    }

    /// Whether the list of `view` (`None`: the Similar tab) is drawn right
    /// now: as the view itself or as a tab of the browsing panel.
    fn list_on_screen(&self, view: Option<View>) -> bool {
        view.is_some_and(|view| self.view_on_screen(view)) || self.browsing_tab_shows(view)
    }
}
