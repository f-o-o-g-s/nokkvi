//! Over the Cover (`settings.player_bar_over_cover`): the player bar leaves
//! its dock and shows over a cover that plays the song.
//!
//! [`Nokkvi::bar_place`] is the one answer to where the bar goes:
//! [`BarPlace::Docked`] (today's behaviour, a Player Bar pane included),
//! [`BarPlace::OverCover`] or [`BarPlace::Floating`]. Theater Mode keeps its
//! own path and is never asked.
//!
//! **Whether the bar is lifted never reads what is drawn**
//! ([`Nokkvi::bar_lift_eligible`]): the setting, the screen, the layout's
//! structure and, in the classic layout, the current view and the Artwork
//! Column mode. The bar's own height can change none of them, so a lifted bar
//! that gives its room back to the panes cannot dock itself again (a square
//! pane's width follows the grid's height). What is drawn only picks between
//! a host and floating.

use iced::{Rectangle, widget::pane_grid::Pane};
use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeEdge, PanelKind},
    player_settings::ArtworkColumnMode,
};
use tracing::debug;

use crate::{Nokkvi, View, theme};

/// The narrowest host the lifted bar is drawn in: the bar's own floor for
/// room to lay out the transport, a seek bar worth using, the modes' kebab,
/// the app menu and the volume (`player_bar::PANE_SCALE_MIN_WIDTH`, measured
/// by the mode-cull thresholds). Logical pixels, so Interface Scale keeps it.
/// A narrower host is passed over (the next one, or floating).
pub(crate) const LIFTED_BAR_MIN_WIDTH: f32 = crate::widgets::player_bar::PANE_SCALE_MIN_WIDTH;

/// The panels that can host the lifted bar, in host order. Each shows the
/// playing song (Browsing Art on the playing song; following a view it hosts
/// from its top edge, [`LiftEdge::Top`]).
pub(crate) const COVER_HOSTS: [PanelKind; 4] = [
    PanelKind::NowPlaying,
    PanelKind::Artwork,
    PanelKind::Visualizer,
    PanelKind::Lyrics,
];

/// Where the player bar goes ([`Nokkvi::bar_place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarPlace {
    /// Docked where the layout puts it, exactly as with the setting off.
    Docked,
    /// Lifted over a cover on screen.
    OverCover(BarHost),
    /// Lifted, but no cover that could host it is drawn right now: the bar
    /// floats over the bottom of the content area.
    Floating,
}

impl BarPlace {
    /// The word `nokkvi status` reports (`bar`).
    pub(crate) fn status_word(self) -> &'static str {
        match self {
            Self::Docked => "docked",
            Self::OverCover(_) => "over-cover",
            Self::Floating => "floating",
        }
    }
}

/// A cover the lifted bar is drawn over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarHost {
    /// A pane showing one of [`COVER_HOSTS`].
    Pane(Pane, PanelKind),
    /// The classic Queue's artwork column.
    QueueArtwork,
}

impl BarHost {
    /// The host's name in `nokkvi status` (`bar_host`).
    pub(crate) fn status_word(self) -> &'static str {
        match self {
            Self::Pane(_, kind) => kind.key(),
            Self::QueueArtwork => "queue-artwork",
        }
    }
}

/// The edge of the host the lifted bar sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiftEdge {
    Bottom,
    /// Browsing Art following a library view: its text pill and links sit
    /// at the bottom, so the bar comes from the top.
    Top,
}

impl Nokkvi {
    /// Whether the bar is lifted wherever the pane grid is drawn: the
    /// setting is on and the layout HOLDS a cover pane (behind a tab or a
    /// collapsed square still counts). The grid's own question, so it never
    /// reads `layout_active` (which reads the grid's fit): the player bar's
    /// grid height, its dock and its pane's room follow it.
    pub(crate) fn grid_bar_lifted(&self) -> bool {
        self.settings.player_bar_over_cover
            && COVER_HOSTS
                .into_iter()
                .any(|kind| self.layout.pane_of(kind).is_some())
    }

    /// Whether the bar is lifted right now: the setting is on, the screen is
    /// Home outside Theater Mode, and the screen state holds a cover host.
    /// With the panes drawn that is [`Self::grid_bar_lifted`]; where one view
    /// fills the content area (the classic layout, a window too small for the
    /// panes, a view zoomed over them) it is the Queue's artwork column:
    /// the Queue fills the content area alone (not the Ctrl+E split) and its
    /// Artwork Column mode is not Never.
    ///
    /// The classic Albums column does not host while a Browsing Art pane
    /// following Albums does: a pane is a placement the user chose and it
    /// stays put across views, while the classic column comes and goes with
    /// its view, so the bar would dock and lift at every view switch.
    pub(crate) fn bar_lift_eligible(&self) -> bool {
        if !self.settings.player_bar_over_cover
            || self.screen != crate::Screen::Home
            || self.theater.active
        {
            return false;
        }
        if self.layout_active() {
            return self.grid_bar_lifted();
        }
        self.current_view == View::Queue
            && !self.split_view_active()
            && theme::artwork_column_mode() != ArtworkColumnMode::Never
    }

    /// Where the player bar goes right now (module docs).
    pub(crate) fn bar_place(&self) -> BarPlace {
        if !self.bar_lift_eligible() {
            return BarPlace::Docked;
        }
        self.lifted_bar_host()
            .map_or(BarPlace::Floating, BarPlace::OverCover)
    }

    /// The first cover drawn right now that is roomy enough for the bar.
    fn lifted_bar_host(&self) -> Option<BarHost> {
        if !self.layout_active() {
            let rect = self.queue_artwork_rect()?;
            return Self::roomy(rect).then_some(BarHost::QueueArtwork);
        }
        COVER_HOSTS.into_iter().find_map(|kind| {
            // Shown: its tab is up and it is not a square without room.
            if !self.layout.has(kind) {
                return None;
            }
            let pane = self.layout.pane_of(kind)?;
            Self::roomy(self.pane_body_rect(pane)).then_some(BarHost::Pane(pane, kind))
        })
    }

    /// Whether `rect` has room for the lifted bar.
    fn roomy(rect: Rectangle) -> bool {
        rect.width >= LIFTED_BAR_MIN_WIDTH
            && rect.height >= crate::widgets::player_bar::player_bar_height()
    }

    /// The classic Queue's artwork column, where it is drawn beside the list
    /// (the lowered layout: it runs the window's full height). `None` where
    /// the column is not drawn (Auto without room, a stacked cover).
    fn queue_artwork_rect(&self) -> Option<Rectangle> {
        use crate::widgets::base_slot_list_layout::HORIZONTAL_ARTWORK_STRIPE;
        if self.current_view != View::Queue || !self.queue_has_artwork_panel() {
            return None;
        }
        let list = self.lowered_player_bar_width()?;
        let x = self.side_nav_inset() + list + HORIZONTAL_ARTWORK_STRIPE;
        let width = (self.content_pane_width() - list - HORIZONTAL_ARTWORK_STRIPE).max(0.0);
        Some(Rectangle {
            x,
            y: 0.0,
            width,
            height: self.window.height,
        })
    }

    /// The window rectangle of `host`, the box the lifted bar is drawn in.
    pub(crate) fn lifted_bar_host_rect(&self, host: BarHost) -> Rectangle {
        match host {
            BarHost::Pane(pane, _) => self.pane_body_rect(pane),
            BarHost::QueueArtwork => self.queue_artwork_rect().unwrap_or_default(),
        }
    }

    /// The edge of `host` the lifted bar sits on.
    pub(crate) fn lifted_bar_edge(&self, host: BarHost) -> LiftEdge {
        match host {
            BarHost::Pane(_, PanelKind::Artwork) if !self.artwork_pane_shows_playing() => {
                LiftEdge::Top
            }
            BarHost::Pane(..) | BarHost::QueueArtwork => LiftEdge::Bottom,
        }
    }

    /// The box a floating bar sits at the bottom of: the content column,
    /// down to the window's bottom edge, or to the top of a navigation bar
    /// that runs along it (docked on the window's bottom edge, or on the
    /// bottom of a pane that reaches it), so the navigation stays in reach.
    pub(crate) fn floating_bar_rect(&self) -> Rectangle {
        let span = self.bottom_chrome_span();
        let nav = self.chrome_rect(Chrome::NavBar);
        let nav_on_bottom = self.chrome_place(Chrome::NavBar).edge() == ChromeEdge::Bottom
            && nav.height > 0.0
            && nav.y + nav.height >= self.window.height - 0.5
            && nav.x < span.left + span.width
            && nav.x + nav.width > span.left;
        let bottom = if nav_on_bottom {
            nav.y - self.chrome_handle_height(Chrome::NavBar)
        } else {
            self.window.height
        };
        Rectangle {
            x: span.left,
            y: 0.0,
            width: span.width,
            height: bottom.max(0.0),
        }
    }

    /// Where the lifted bar is drawn right now, and on which edge of that
    /// box; `None` while the bar is docked, and in the layout editor while a
    /// pane is held by its title bar or its body is a panel picker (the
    /// bar's preview would cover the drop and the choices).
    pub(crate) fn lifted_bar_box(&self) -> Option<(Rectangle, LiftEdge)> {
        if self.layout.editing
            && (self.lifted_pane().is_some() || self.layout.choosing_panel.is_some())
        {
            return None;
        }
        match self.bar_place() {
            BarPlace::Docked => None,
            BarPlace::OverCover(host) => {
                Some((self.lifted_bar_host_rect(host), self.lifted_bar_edge(host)))
            }
            BarPlace::Floating => Some((self.floating_bar_rect(), LiftEdge::Bottom)),
        }
    }

    /// How far up from the window's bottom edge the lifted bar reaches when
    /// it sits on that edge (floating, or over a host that touches it), so
    /// the toast strip rides above it; 0 otherwise.
    pub(crate) fn lifted_bar_on_window_bottom(&self) -> f32 {
        let floor = self.floating_bar_rect();
        let floor = floor.y + floor.height;
        match self.lifted_bar_box() {
            Some((host, LiftEdge::Bottom)) if host.y + host.height >= floor - 0.5 => {
                self.window.height - floor + crate::widgets::player_bar::player_bar_height() + 12.0
            }
            Some(_) | None => 0.0,
        }
    }

    /// Tell the bars whether the player bar is lifted (`theme::bar_lifted`):
    /// a lifted bar takes no room, so every page grows by its height, and a
    /// Standard bar carries the metadata strip. Returns whether that changed,
    /// which resizes every page. `LayoutState::bar_lifted` is this app's own
    /// record, so an app that never lifts the bar never writes the flag.
    pub(crate) fn sync_bar_host(&mut self) -> bool {
        let lifted = self.bar_lift_eligible();
        if lifted == self.layout.bar_lifted {
            return false;
        }
        debug!(" [LAYOUT] the player bar is lifted over the cover: {lifted}");
        self.layout.bar_lifted = lifted;
        theme::set_bar_lifted(lifted);
        true
    }

    /// Whether `pane` is a Player Bar pane that steps aside while the bar is
    /// lifted: it shows the panel with no other tab and nothing docked on it
    /// (a navigation docked there would go with it).
    /// It is given no size and listed in `LayoutState::collapsed`, like a
    /// square pane without room, so its neighbours take the space. Never
    /// under the open editor, where it is drawn short with a hint so it can
    /// be removed or kept for when the setting is off.
    pub(crate) fn bar_pane_steps_aside(&self, pane: Pane) -> bool {
        self.grid_bar_lifted()
            && self.layout.grid.get(pane) == Some(&PanelKind::PlayerBar)
            && self.layout.tabs(pane).is_none()
            && !self.pane_carries_chrome(pane)
    }
}
