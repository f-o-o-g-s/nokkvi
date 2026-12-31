//! The pixel-scrolled list, once for every view that can show its rows as one
//! (`SlotListView::list`): a layout kept in step with the rows, the wheel and
//! the scrollbar, and what a scroll brings on screen. What differs from view
//! to view is its [`ListTarget`], which lives in that view's own file here.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use iced::Task;

use super::{
    AlbumsTarget, ArtistsTarget, GenresTarget, PlaylistsTarget, SongsTarget, editor::EditorTarget,
    history::HistoryTarget, queue::QueueTarget, radios::RadiosTarget, similar::SimilarTarget,
    stats::StatsTarget,
};
use crate::{
    Nokkvi, View,
    app_message::{Message, SlotListMessage},
    views::expansion::{ExpansionState, SlotListEntry},
    widgets::{
        SlotListPageMessage, SlotListPageState,
        list_layout::{ListItem, ListLayout, ListShape},
        slot_list_view::ListSource,
    },
};

/// One view's side of the list, for the shared handlers below. All functions
/// are associated (no `&self`), as `LoaderTarget`'s are.
pub(crate) trait ListTarget {
    /// The view the rows belong to, `None` for the Similar tab
    /// (`current_target_view`'s terms).
    const VIEW: Option<View>;

    /// Whether the search picks among the loaded rows here, rather than on the
    /// server, which sends other rows.
    const SEARCHES_HERE: bool = false;

    /// `None` while there is no such page (no playlist being edited).
    fn common(app: &Nokkvi) -> Option<&SlotListPageState>;
    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState>;

    /// How the rows are drawn; `None` while the view shows slots.
    fn shape(app: &Nokkvi) -> Option<ListShape>;

    /// A number for the rows and one for the open parent's own (0 where rows
    /// don't open): one of them moves whenever what [`Self::items`] says may
    /// have changed, and none is used twice (`PagedBuffer::generation`,
    /// `RevisedRows::revision`).
    fn revision(app: &Nokkvi) -> (u64, u64);

    /// What else the rows' heights hang on besides their metrics.
    fn look(_app: &Nokkvi) -> u64 {
        0
    }

    /// Every row the view shows, in order: `items[i]` is the row at slot-list
    /// index `i`, an open parent's own rows included ([`tree_items`]). Asked
    /// for only when the layout is to be built again.
    fn items(app: &Nokkvi) -> Vec<ListItem<'_>>;

    /// How many more rows the server has after [`Self::items`]: they show as
    /// their numbers until they are loaded. 0 for a view that loads whole.
    fn missing(_app: &Nokkvi) -> usize {
        0
    }

    /// Fetch what the rows now on screen need: their covers. (A paged view's
    /// next rows are `Nokkvi::lists_load`'s.) Called when other rows show, and
    /// when a page or a reload brought new ones.
    fn on_show(app: &mut Nokkvi) -> Task<Message>;
}

/// The [`ListTarget`] of a view, by [`ListTarget::VIEW`]: the one place that
/// names them all.
macro_rules! with_list_target {
    ($view:expr, $target:ident => $body:expr, $no_list:expr) => {
        match $view {
            Some(View::Queue) => {
                type $target = QueueTarget;
                $body
            }
            Some(View::Albums) => {
                type $target = AlbumsTarget;
                $body
            }
            Some(View::Artists) => {
                type $target = ArtistsTarget;
                $body
            }
            Some(View::Songs) => {
                type $target = SongsTarget;
                $body
            }
            Some(View::Genres) => {
                type $target = GenresTarget;
                $body
            }
            Some(View::Playlists) => {
                type $target = PlaylistsTarget;
                $body
            }
            Some(View::Radios) => {
                type $target = RadiosTarget;
                $body
            }
            Some(View::History) => {
                type $target = HistoryTarget;
                $body
            }
            Some(View::Stats) => {
                type $target = StatsTarget;
                $body
            }
            Some(View::PlaylistEditor) => {
                type $target = EditorTarget;
                $body
            }
            None => {
                type $target = SimilarTarget;
                $body
            }
            Some(View::Harbour | View::Settings) => $no_list,
        }
    };
}

/// Every [`ListTarget::VIEW`].
const LISTS: [Option<View>; 11] = [
    Some(View::Queue),
    Some(View::Albums),
    Some(View::Artists),
    Some(View::Songs),
    Some(View::Genres),
    Some(View::Playlists),
    Some(View::Radios),
    Some(View::History),
    Some(View::Stats),
    Some(View::PlaylistEditor),
    None,
];

/// How `T` draws its rows now: what its settings say, or what a test asks for.
fn shape_of<T: ListTarget>(app: &Nokkvi) -> Option<ListShape> {
    #[cfg(test)]
    if let Some(shape) = T::common(app).and_then(|common| common.slot_list.list_for_test) {
        return Some(shape);
    }
    T::shape(app)
}

/// Row identities (`ListItem::key`) out of server ids: the same row gets the
/// same key again after a reload or a reorder, and a row that is there twice
/// (a song twice in a playlist, an album under its artist and on its own) two.
#[derive(Default)]
pub(crate) struct RowKeys(HashMap<u64, u32>);

impl RowKeys {
    /// The key of the row `id` under the open `parent` (`""`: a row of the
    /// view itself).
    pub(crate) fn of(&mut self, parent: &str, id: &str) -> u64 {
        let first = Self::key_of((parent, id));
        let times = self.0.entry(first).or_insert(0);
        *times += 1;
        if *times == 1 {
            first
        } else {
            Self::key_of((first, *times))
        }
    }

    /// The key of a row that is there once, by what it is.
    pub(crate) fn key_of(of: impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        of.hash(&mut hasher);
        hasher.finish()
    }
}

/// [`ListTarget::items`] for a view whose rows open in place: `parents` with
/// the open one's rows under it. `row` and `child` say what a row carries, its
/// `key` left to this; `child` names it as well.
pub(crate) fn tree_items<'a, P, C: Clone>(
    parents: &'a [P],
    expansion: &'a ExpansionState<C>,
    id: impl Fn(&P) -> &str,
    row: impl Fn(&'a P) -> ListItem<'a>,
    child: impl Fn(&'a C) -> (&'a str, ListItem<'a>),
) -> Vec<ListItem<'a>> {
    let mut keys = RowKeys::default();
    expansion
        .build_flattened_list(parents, &id)
        .into_iter()
        .map(|entry| match entry {
            SlotListEntry::Parent(parent) => ListItem {
                key: keys.of("", id(parent)),
                open: expansion.is_expanded_parent(id(parent)),
                ..row(parent)
            },
            SlotListEntry::Child(own, parent) => {
                let (name, item) = child(own);
                ListItem {
                    key: keys.of(parent, name),
                    ..item
                }
            }
        })
        .collect()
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
        let Some(common) = T::common(self) else {
            return;
        };
        let layout = shape_of::<T>(self).map(|ListShape { metrics, albums }| {
            let source = ListSource {
                revision: T::revision(self),
                look: T::look(self),
                search: if T::SEARCHES_HERE {
                    common.search_query.clone()
                } else {
                    String::new()
                },
                metrics,
                grouped: albums,
                missing: T::missing(self),
            };
            if common.slot_list.list_is_current(&source) {
                return None;
            }
            let layout =
                ListLayout::new(&T::items(self), metrics, albums).with_missing(source.missing);
            Some((source, layout))
        });
        let Some(common) = T::common_mut(self) else {
            return;
        };
        match layout {
            Some(layout) => common.slot_list.show_list(height, layout),
            None => common.slot_list.show_slots(),
        }
    }

    /// [`Self::sync_list`] for the list of `view` (`None`: the Similar tab), if
    /// it has one.
    pub(crate) fn sync_view_list(&mut self, view: Option<View>, height: f32) {
        with_list_target!(view, Target => self.sync_list::<Target>(height), ());
    }

    /// The wheel or the scrollbar moved a list; `None` for any other message.
    /// It moves no cursor and changes no row, and a touchpad sends a burst of
    /// these, so a view's handler never sees them. The end of the update asks
    /// for what the rows it brought on screen need ([`Self::lists_show_more`]).
    pub(crate) fn scroll_list<T: ListTarget>(
        &mut self,
        message: &SlotListPageMessage,
    ) -> Option<Task<Message>> {
        let sought = match message {
            SlotListPageMessage::ScrollListBy(_) => false,
            SlotListPageMessage::ScrollListTo(_) => true,
            _ => return None,
        };
        let Some(common) = T::common_mut(self) else {
            return Some(Task::none());
        };
        let list = &mut common.slot_list;
        if let SlotListPageMessage::ScrollListBy(pixels) = message {
            list.scroll_list_by(*pixels);
        } else if let SlotListPageMessage::ScrollListTo(fraction) = message {
            list.seek_list(*fraction);
        }
        list.record_scroll();
        if sought {
            list.covers_wait_for_the_seek();
        }
        let at = list.scroll_generation_id;
        let fade = T::VIEW.map(|view| self.scrollbar_fade_timer(view));
        let settle = sought.then(|| {
            super::slot_list::seek_settled_after(at, |at| SlotListMessage::ListRests(T::VIEW, at))
        });
        Some(Task::batch(fade.into_iter().chain(settle)))
    }

    /// The scrollbar drag of the list of `view` came to rest, unless another
    /// scroll overtook it: the end of this update fetches for the rows it
    /// stopped on.
    pub(super) fn list_rests(&mut self, view: Option<View>, generation: u64) {
        let common = with_list_target!(view, Target => Target::common_mut(self), None);
        if let Some(common) = common
            && common.slot_list.scroll_generation_id == generation
        {
            common.slot_list.seek_settled();
        }
    }

    /// Fetch what the rows a list now shows need, if the update just run
    /// changed them. The handlers plan their own fetches before the layout and
    /// the scroll they caused are in place ([`Self::sync_list`]).
    /// A roulette spin moves the rows every frame and paces its own fetches;
    /// the rows it stops on are fetched here once it is over.
    pub(crate) fn list_shows_more<T: ListTarget>(&mut self) -> Option<Task<Message>> {
        T::common(self)?.slot_list.list()?;
        let spins = (self.roulette.as_ref()).is_some_and(|spin| Some(spin.view) == T::VIEW);
        if spins || !self.list_on_screen(T::VIEW) {
            return None;
        }
        T::common_mut(self)?
            .slot_list
            .list_rows_changed()
            .then(|| T::on_show(self))
    }

    /// Every list on screen fetches its covers again after this update: a tick
    /// in one view's menu changes the rows under an open one of another.
    pub(crate) fn lists_want_covers_again(&mut self) {
        for view in LISTS {
            if let Some(common) = with_list_target!(view, Target => Target::common_mut(self), None)
            {
                common.slot_list.list_wants_covers_again();
            }
        }
    }

    /// [`Self::list_shows_more`] for every view.
    pub(crate) fn lists_show_more(&mut self) -> Vec<Task<Message>> {
        LISTS
            .into_iter()
            .filter_map(
                |view| with_list_target!(view, Target => self.list_shows_more::<Target>(), None),
            )
            .collect()
    }

    /// Whether the list of `view` (`None`: the Similar tab) is drawn right
    /// now: as the view itself or as a tab of the browsing panel.
    pub(super) fn list_on_screen(&self, view: Option<View>) -> bool {
        view.is_some_and(|view| self.view_on_screen(view)) || self.browsing_tab_shows(view)
    }
}
