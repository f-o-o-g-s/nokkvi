//! One Strip (`settings.nav_one_strip`): whether the top navigation and the
//! Compact toolbar of the list right under it share one line.
//!
//! Two questions, two functions, as for the bars' docks (`update/layout.rs`
//! "The bars"):
//!
//! - [`Nokkvi::nav_line`] is what is drawn right now, and whose toolbar is on
//!   the line.
//! - [`Nokkvi::grid_line_pane`] is what the pane grid is measured with. It
//!   reads the split tree, the docks, the tabs and the settings ONLY. The
//!   panes' sizes hang on the navigation's height, so a read of them from here
//!   (`LayoutState::regions`, `main_pane_heir`, `layout_active`, or
//!   `LayoutState::has` for a cover pane, which a square lock takes off screen
//!   by size) would ask itself.
//!
//! While the grid is drawn the first answers from the second, so the height
//! drawn and the height measured are one number.

use iced::{
    Size,
    widget::pane_grid::{self, Axis, Pane},
};
use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeDock, ChromeEdge, PanelKind},
    player_settings::{NavLayout, TrackInfoDisplay},
};
use tracing::debug;

use crate::{
    Nokkvi, View, theme,
    update::layout::ChromePlace,
    widgets::nav_bar::{LineForm, LineShape, line_needs, plan_line_form},
};

/// What the top navigation is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavLine {
    /// A strip of its own, with each page's toolbar in the page: One Strip is
    /// off, or no one list is right under the bar.
    TwoStrips,
    /// The line, its tools' half empty: what the tabs lead to now has no
    /// toolbar to share (Settings, the playlist editor, the split view, whose
    /// queue keeps its own beside the browser's). The tabs stay where they are.
    Held,
    /// The line, with this view's toolbar on it.
    Shared(View),
}

impl NavLine {
    /// Whether the bar is the one line, whoever's tools are on it.
    pub(crate) const fn is_line(self) -> bool {
        match self {
            Self::TwoStrips => false,
            Self::Held | Self::Shared(_) => true,
        }
    }
}

/// Where the toolbar of the view the keyboard is in was drawn when a message
/// ended. A search field rebuilt somewhere else has lost the keyboard
/// ([`Nokkvi::refocus_moved_search`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ToolbarSpot {
    view: View,
    /// Where the line is, for a toolbar that is on it.
    line: Option<ChromePlace>,
}

/// The pane whose top edge is the whole of `node`'s, by the tree's shape: a
/// pane kept square that has no room still counts, or the answer would turn
/// on the size it decides. `None` where panes sit side by side there.
fn top_edge_pane(node: &pane_grid::Node) -> Option<Pane> {
    match node {
        pane_grid::Node::Pane(pane) => Some(*pane),
        pane_grid::Node::Split {
            axis: Axis::Horizontal,
            a,
            ..
        } => top_edge_pane(a),
        pane_grid::Node::Split {
            axis: Axis::Vertical,
            ..
        } => None,
    }
}

/// Whether Auto stacks the cover above the list of one view filling `size`:
/// what is right under the navigation is then the cover. Every view answers
/// alike, so no tab click changes it.
fn cover_stacks_over(size: Size) -> bool {
    use crate::widgets::base_slot_list_layout::{
        ArtworkBleed, ArtworkOrientation, BaseSlotListLayoutConfig, resolve_artwork_layout,
    };
    resolve_artwork_layout(&BaseSlotListLayoutConfig {
        window_width: size.width,
        window_height: size.height,
        show_artwork_column: true,
        slot_list_chrome: 0.0,
        bleed: ArtworkBleed::NONE,
        in_pane: false,
    })
    .is_some_and(|artwork| artwork.orientation == ArtworkOrientation::Vertical)
}

impl Nokkvi {
    /// Whether the settings allow the line: One Strip is on, the navigation is
    /// the top bar with no song info in it, the toolbars are Compact, and no
    /// cover is kept above the lists.
    fn one_strip_set(&self) -> bool {
        self.settings.nav_one_strip
            && theme::nav_layout() == NavLayout::Top
            && theme::track_info_display() != TrackInfoDisplay::TopBar
            && theme::is_toolbar_compact()
            && !theme::artwork_column_mode().is_vertical()
    }

    /// The pane a nav tab changes, by the tree's shape: the main pane, or in a
    /// layout without one the only pane that could take the role
    /// (`main_pane_heir`: a pinned view, no tabs behind it; the main view is
    /// never a tab). Of several the
    /// largest takes it, which is a question of sizes, so they have no answer
    /// here.
    fn nav_tabs_pane(&self) -> Option<Pane> {
        if let Some(main) = self.layout.pane_of(PanelKind::Main) {
            return Some(main);
        }
        let mut lists = self.layout.lone_view_panes().map(|(pane, _)| pane);
        let only = lists.next()?;
        lists.next().is_none().then_some(only)
    }

    /// The pane whose list shares its toolbar's line with the navigation while
    /// the pane grid is drawn; `None` where the two keep their own strips. The
    /// grid's own question (module docs). `editor` is the layout editor open:
    /// its handles and title bars sit between the two.
    ///
    /// It is the pane the nav tabs change, with the bar right above its list:
    /// docked on its top edge, or along the window's with that pane the only
    /// one under it, and no strip row or player bar in between.
    pub(crate) fn grid_line_pane(&self, editor: bool) -> Option<Pane> {
        if editor || !self.one_strip_set() || self.grid_nav_layout() != NavLayout::Top {
            return None;
        }
        if theme::top_strip_row_mode(true) && !self.layout.has(PanelKind::MetadataStrip) {
            return None;
        }
        let place = self.grid_chrome_place(Chrome::NavBar);
        if place.edge() != ChromeEdge::Top || self.grid_chrome_place(Chrome::PlayerBar) == place {
            return None;
        }
        let under = match place {
            ChromePlace::Pane(pane, _) => pane,
            ChromePlace::Window(_) => top_edge_pane(self.layout.grid.layout())?,
            ChromePlace::Panel(_) => return None,
        };
        // On the pane's own top edge the player bar is between them too.
        if self.grid_chrome_place(Chrome::PlayerBar) == ChromePlace::Pane(under, ChromeEdge::Top) {
            return None;
        }
        // A layout's only pane is one view filling the content area, where
        // Auto may stack the cover (`PaneBox::in_pane`).
        let cover_above = self.layout.is_single() && cover_stacks_over(self.grid_window_size());
        (self.nav_tabs_pane() == Some(under) && !cover_above).then_some(under)
    }

    /// Whether one view filling the content area has the bar's line above it.
    /// The navigation is then at home or on a window edge.
    fn one_view_has_line(&self) -> bool {
        // The player bar's dock and not its place: with Over the Cover on the
        // place changes with the view, and the line with every tab.
        self.one_strip_set()
            && !theme::top_strip_row_mode(true)
            && self.chrome_place(Chrome::NavBar) == ChromePlace::Window(ChromeEdge::Top)
            && self.layout.chrome.of(Chrome::PlayerBar) != ChromeDock::Window(ChromeEdge::Top)
            && !cover_stacks_over(Size::new(self.content_pane_width(), self.window.height))
    }

    /// Whether panes are drawn, or are what Settings and the playlist editor
    /// cover for now.
    fn panes_hold_the_lists(&self) -> bool {
        self.layout_active()
            || (!self.layout.is_classic()
                && self.layout_fits()
                && !self.layout.main_zoomed
                && !self.split_zoomed())
    }

    /// What the top navigation is drawn as right now.
    pub(crate) fn nav_line(&self) -> NavLine {
        if self.screen != crate::Screen::Home
            || self.theater.active
            || self.layout.editing
            || !self.one_strip_set()
        {
            return NavLine::TwoStrips;
        }
        let covering = matches!(self.current_view, View::Settings | View::PlaylistEditor);
        let view = if self.layout_active() {
            self.grid_line_pane(false)
                .and_then(|pane| self.pane_view(pane))
        } else if covering && self.panes_hold_the_lists() {
            // They cover the panes for a moment, and keep the form the
            // navigation has there.
            self.grid_line_pane(false).map(|_| self.current_view)
        } else {
            self.one_view_has_line().then_some(self.current_view)
        };
        match view {
            None => NavLine::TwoStrips,
            Some(View::Settings | View::PlaylistEditor) => NavLine::Held,
            Some(View::Queue) if self.split_view_active() => NavLine::Held,
            Some(view) => NavLine::Shared(view),
        }
    }

    /// Whether `view`'s page leaves its header out because its toolbar is on
    /// the navigation's line. A page that is not on screen answers as if its
    /// tab had just been pressed, so its rows are counted for the place it
    /// comes up in. Never ask it for a page in the browsing panel, which keeps
    /// its header.
    pub(crate) fn toolbar_on_line(&self, view: View) -> bool {
        self.one_strip_set() && self.toolbar_on_line_on(view, self.nav_line())
    }

    /// [`Self::toolbar_on_line`] with the navigation drawn as `line`, which a
    /// caller asking for every page reads once.
    pub(crate) fn toolbar_on_line_on(&self, view: View, line: NavLine) -> bool {
        if !self.one_strip_set() {
            return false;
        }
        if self.view_on_screen(view) {
            return line == NavLine::Shared(view);
        }
        if view == View::Queue && self.queue_in_split_pane() {
            return false;
        }
        if self.panes_hold_the_lists() {
            // A view with no pane opens in the main pane, or makes the one
            // list's pane that.
            return self
                .grid_line_pane(self.layout.editing)
                .is_some_and(|line| {
                    self.layout
                        .pane_of(self.view_panel_kind(view))
                        .is_none_or(|own| own == line)
                });
        }
        !self.layout.editing && self.one_view_has_line()
    }

    /// Tell the bars whether the top navigation is the line it shares with a
    /// toolbar (`theme::nav_on_line`), which sets its height and with it every
    /// page's. `LayoutState::nav_on_line` is this app's own record, as the
    /// hosts' are ([`Self::sync_strip_host`]). Returns whether that changed.
    pub(crate) fn sync_nav_line(&mut self) -> bool {
        let on_line = self.nav_line().is_line();
        if on_line == self.layout.nav_on_line {
            return false;
        }
        debug!(" [LAYOUT] the navigation shares its line with a toolbar: {on_line}");
        self.layout.nav_on_line = on_line;
        theme::set_nav_on_line(on_line);
        true
    }

    /// Whether the line shows one view button with a menu in place of the
    /// tabs: Single View Button, which acts on One Strip's line only.
    pub(crate) fn draws_view_button(&self) -> bool {
        self.settings.nav_view_button && self.nav_line().is_line()
    }

    /// Whether the view button's open menu still has its button and a row.
    /// Asked only while it is open: the bar's own data answers, so what the
    /// menu lists and when it closes are one rule.
    pub(crate) fn view_menu_stands(&self) -> bool {
        self.nav_bar_view_data_on(self.nav_bar_width(), self.nav_line())
            .opens_views()
    }

    /// The view the keyboard highlight starts on (Focus Navigation): the one
    /// the view button names, which is the line's list, or with tabs the view
    /// the keys act on.
    pub(crate) fn nav_focus_start(&self) -> View {
        match self.nav_line() {
            NavLine::Shared(view) if self.settings.nav_view_button => view,
            NavLine::Shared(_) | NavLine::Held | NavLine::TwoStrips => self.current_view,
        }
    }

    /// The width the top navigation lays out against: beside the lowered
    /// artwork the list's, on a pane its pane's, else the window's.
    pub(crate) fn nav_bar_width(&self) -> f32 {
        self.artwork_bleed()
            .bottom
            .or_else(|| self.chrome_pane_width(Chrome::NavBar))
            .unwrap_or(self.window.width)
    }

    /// Whether `view`'s search is in use: it holds a query or the keyboard.
    pub(crate) fn search_in_use(&self, view: View) -> bool {
        self.view_page(view).is_some_and(|page| {
            let common = page.common();
            common.search_input_focused || !common.search_query.is_empty()
        })
    }

    /// Each page's `search_input_focused` from `focused`, the widget that holds
    /// the keyboard after a left press. iced's text input takes the focus on a
    /// click and gives it up to a press anywhere else without a message of
    /// ours, and the flag is what [`Self::search_in_use`] reads: a search left
    /// by a click on a row kept the line's name slot away and the queue's
    /// playlist name cut short until the next `/` and Escape.
    pub(crate) fn settle_search_focus(&mut self, focused: Option<&iced::widget::Id>) {
        for &view in View::ALL {
            if let Some(page) = self.view_page_mut(view) {
                let id = iced::widget::Id::new(page.search_input_id());
                page.common_mut().search_input_focused = focused == Some(&id);
            }
        }
    }

    /// The form of the tabs on a line `width` wide of `shape`, from the form
    /// the line was last settled in ([`Self::settle_line_form`]): `view()` is
    /// pure, and the hysteresis needs the form before.
    pub(crate) fn line_form_at(&self, shape: &LineShape, width: f32) -> LineForm {
        plan_line_form(width, line_needs(shape), self.nav_line_form)
    }

    /// Keep the form of the line's tabs (`Nokkvi::nav_line_form`) up with the
    /// line's width, as `player_bar_layout` is kept with the bar's. Runs after
    /// every message, so the form a view draws is never more than the width's
    /// own answer from it.
    pub(crate) fn settle_line_form(&mut self) {
        // Off, nothing of the line runs: the setting is read first.
        if !self.settings.nav_one_strip || !self.nav_line().is_line() {
            return;
        }
        let width = self.nav_bar_width();
        let form = self.line_form_at(&self.line_shape(), width);
        if form != self.nav_line_form {
            debug!(" [LAYOUT] the line's tabs are drawn as {form:?} at {width} px");
            self.nav_line_form = form;
        }
    }

    /// A toolbar that moved between its page and the line, or with the line to
    /// another edge, was built anew there: a search being typed in it takes
    /// the keyboard again. A view's toolbar coming onto the line with a filled
    /// search at rest gets its caret at the front: the fresh field is laid out
    /// narrower than its text for a frame, and the text stayed scrolled by a
    /// character after it grew (`iosphzzq`). `None` where nothing moved.
    pub(crate) fn refocus_moved_search(&mut self) -> Option<iced::Task<crate::Message>> {
        let view = self.current_view;
        let spot = ToolbarSpot {
            view,
            line: self
                .toolbar_on_line(view)
                .then(|| self.chrome_place(Chrome::NavBar)),
        };
        let was = self.layout.toolbar_spot.replace(spot)?;
        let page = self.view_page(view)?;
        let common = page.common();
        if was.view != view && spot.line.is_some() {
            return (!common.search_input_focused && !common.search_query.is_empty()).then(|| {
                iced::widget::operation::text_input::move_cursor_to_front(page.search_input_id())
            });
        }
        (was.view == view && was.line != spot.line && common.search_input_focused)
            .then(|| crate::widgets::focus_text_input(page.search_input_id()))
    }
}
