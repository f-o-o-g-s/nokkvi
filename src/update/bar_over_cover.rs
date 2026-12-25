//! Over the Cover (`settings.player_bar_over_cover`): the player bar leaves
//! its dock and shows over a cover that plays the song.
//!
//! [`Nokkvi::bar_place`] is the one answer to where the bar goes:
//! [`BarPlace::Docked`] (today's behaviour, a Player Bar pane included),
//! [`BarPlace::OverCover`] or [`BarPlace::Floating`]. Theater Mode keeps its
//! own path (`theater_card.rs` for the Now Playing card) and is never asked.
//!
//! **Whether the bar is lifted never reads what is drawn**
//! ([`Nokkvi::bar_lift_eligible`]): the setting, the screen, the layout's
//! structure and, in the classic layout, the current view and the Artwork
//! Column mode. The bar's own height can change none of them, so a lifted bar
//! that gives its room back to the panes cannot dock itself again (a square
//! pane's width follows the grid's height). What is drawn only picks between
//! a host and floating.

use std::time::{Duration, Instant};

use iced::{Point, Rectangle, widget::pane_grid::Pane};
use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeEdge, PanelKind},
    player_settings::{
        ArtworkColumnMode, CoverCardPosition, NavLayout, OverCoverStyle, PlayerStyle,
    },
};
use tracing::debug;

use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, OpenMenu},
    state::{BarFace, CardSpot, HIDE_DELAY, LiftedBarItem, LiftedBox, TransientChrome},
    theme::{self, PlayerDock, PlayerFace},
    update::{components::Playing, layout::ChromePlace, theater_card::TheaterCard},
    widgets::cover_card::CardRoom,
};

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

/// Where the Now Playing card is drawn ([`Nokkvi::cover_card_place`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CardPlace {
    /// The cover it sits on; `None` while it floats.
    pub host: Option<BarHost>,
    /// The box it sits on, in window coordinates: the host's cover (a
    /// Native cover's centred square), or the floating box. Its size picks
    /// the card's, and a move over it brings the card up.
    pub area: Rectangle,
    /// Where on `area` it sits, in force ([`Nokkvi::card_position_on`]):
    /// the Card Position setting, Bottom hung from the top edge on Browsing
    /// Art following a view, Bottom while floating.
    pub position: CoverCardPosition,
    /// What it is clipped to and takes the pointer inside
    /// ([`card_clip`](crate::widgets::cover_card::card_clip)): `area` on an
    /// edge, the card's own slot in the middle.
    pub clip: Rectangle,
}

impl CardPlace {
    /// The card at rest, in window coordinates: its slide at 0
    /// ([`card_slid_rect`](crate::widgets::cover_card::card_slid_rect)).
    pub(crate) fn rest(&self) -> Rectangle {
        self.slid(0.0)
    }

    /// The card `offset` of the way out of sight, whole: the drawing and the
    /// pointer's tests both read it
    /// ([`card_slid_rect`](crate::widgets::cover_card::card_slid_rect)).
    pub(crate) fn slid(&self, offset: f32) -> Rectangle {
        use crate::widgets::cover_card::{card_gutter, card_slid_rect};
        card_slid_rect(
            self.area,
            self.position,
            card_gutter(self.area.size()),
            offset,
        )
    }

    /// Whether the card sits along the top of its cover, by the position in
    /// force (a Bottom card hung from the top on Browsing Art following a
    /// view included): its ⋯ opens below itself there
    /// (`CoverCardData::at_top`), not up out of the cover over the tab
    /// strip, the pane above or the top navigation.
    pub(crate) fn at_top(&self) -> bool {
        self.position == CoverCardPosition::Top
    }
}

/// Where the Now Playing card is drawn right now ([`Nokkvi::card_site`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CardSite {
    /// Theater Mode's, over its whole window ([`Nokkvi::theater_card`]).
    Theater(TheaterCard),
    /// Lifted in Over the Cover's Card style: on a cover, or floating
    /// ([`Nokkvi::cover_card_place`]).
    Cover(CardPlace),
    /// A Now Playing Card pane's own panel: the card inside the pane's
    /// margin, in window coordinates ([`Nokkvi::card_pane_rect`]).
    Pane(Rectangle),
    /// Docked in the player bar's place ([`PlayerDock::Card`], or
    /// [`PlayerDock::ShortCard`] in a low window): the card
    /// inside its band, in window coordinates
    /// ([`Nokkvi::docked_card_rect`]).
    Dock(Rectangle),
}

/// The Now Playing card in its pane or at a dock, in window coordinates
/// ([`Nokkvi::standing_card`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StandingCard {
    pub card: Rectangle,
    /// What it is drawn in: its pane's body and the gaps beside it, or its
    /// band. The card's shadow darkens the gap and ends there: it falls on no
    /// pane or bar beside it.
    pub clip: Rectangle,
}

impl CardSite {
    /// What the card there is fitted to: the cover it sits on, or its pane
    /// ([`in_pane`](crate::widgets::cover_card::in_pane)). A docked card is
    /// the card of a pane as big.
    pub(crate) fn room(self) -> CardRoom {
        match self {
            Self::Theater(card) => CardRoom::Cover(card.area.size()),
            Self::Cover(place) => CardRoom::Cover(place.area.size()),
            Self::Pane(card) | Self::Dock(card) => {
                crate::widgets::cover_card::in_pane(card.size()).0
            }
        }
    }

    /// Which of its places this is.
    pub(crate) fn spot(self) -> CardSpot {
        match self {
            Self::Theater(_) => CardSpot::Theater,
            Self::Cover(_) => CardSpot::Cover,
            Self::Pane(_) => CardSpot::Pane,
            Self::Dock(_) => CardSpot::Dock,
        }
    }
}

/// The narrowest cover the Now Playing card sits on: under it the card
/// floats ([`Nokkvi::cover_card_place`]). The card's song row keeps a title
/// worth reading beside its buttons down to here.
pub(crate) const CARD_MIN_COVER_WIDTH: f32 = 260.0;

/// The narrowest dock the Now Playing card is drawn in: the least card a pane
/// holds, with the margin at its two ends.
pub(crate) const CARD_BAND_MIN_WIDTH: f32 =
    crate::widgets::cover_card::PANE_MIN_CARD.width + 2.0 * crate::widgets::cover_card::PANE_MARGIN;

/// Which Now Playing card a window has the height for
/// ([`Nokkvi::player_form`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayerForm {
    Tall,
    Short,
}

/// The tallest top chrome the settings give a view, whatever is drawn right
/// now: the top bar on a strip of its own or on a list's line, and the strip
/// row where the strip mode puts one there.
fn tallest_top_chrome() -> f32 {
    let top_nav = theme::nav_layout() == NavLayout::Top;
    let nav = if top_nav {
        theme::nav_strip_height().max(theme::nav_line_height())
    } else {
        0.0
    };
    let strip = if theme::top_strip_row_mode(top_nav) {
        crate::widgets::track_info_strip::STRIP_HEIGHT_WITH_SEPARATOR
    } else {
        0.0
    };
    nav + strip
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
    /// What the docked player is drawn as wherever it is docked, by what the
    /// user set up alone (the settings, the layout's tree, the window's
    /// size): the pane grid is measured with it, so it never reads what is
    /// drawn.
    ///
    /// The card, wherever the player is the card ([`Self::player_style`]): what
    /// a pane shows is what the player looks like, so it looks the same where
    /// the pane is not drawn. In a low window it is the short card ([`Self::player_form`]), which
    /// takes no more height than the bar; the bar stands in for it only in a
    /// window too narrow for any card.
    pub(crate) fn docked_face(&self) -> PlayerFace {
        if self.player_style() != PlayerStyle::Card || self.dock_width() < CARD_BAND_MIN_WIDTH {
            return PlayerFace::Bar;
        }
        match self.player_form() {
            PlayerForm::Tall => PlayerFace::Card,
            PlayerForm::Short => PlayerFace::ShortCard,
        }
    }

    /// Whether the window has the height for the tall card, by its size
    /// and what the user set up: the tallest top chrome the settings give, a
    /// Settings page of use and the card's band, and the panes' least height
    /// with that card docked or in its pane. Heights only: a window made wider
    /// never turns the player tall, and no view has another form than the
    /// next.
    fn player_form(&self) -> PlayerForm {
        let band = crate::widgets::cover_card::DOCK_BAND;
        let page = self.window.height - tallest_top_chrome() - band;
        if page >= crate::views::settings::LEAST_PAGE_HEIGHT && self.panes_fit_a_tall_card() {
            PlayerForm::Tall
        } else {
            PlayerForm::Short
        }
    }

    /// The least height of a Now Playing Card pane's card: the docked one's,
    /// so a pane as low as it goes has the card Settings has.
    pub(crate) fn card_least_height(&self) -> f32 {
        match self.player_form() {
            PlayerForm::Tall => crate::widgets::cover_card::PANE_MIN_CARD.height,
            PlayerForm::Short => crate::widgets::cover_card::SHORT_CARD,
        }
    }

    /// The width of the content column by the Nav Layout setting: the
    /// window's, less a sidebar (one docked on a pane is back on the window
    /// wherever the panes are not drawn).
    fn dock_width(&self) -> f32 {
        let sidebar = match theme::nav_layout() {
            NavLayout::Side => crate::widgets::side_nav_bar::side_nav_total_width(),
            NavLayout::Top | NavLayout::None => 0.0,
        };
        self.window.width - sidebar
    }

    /// What the player does at its dock right now: lifted off it
    /// ([`Self::bar_lift_eligible`]), or its face there. The login screen
    /// knows the bar alone, and so does Theater Mode unless it draws the card:
    /// the lists behind it keep the height the docked card leaves them then.
    fn player_dock(&self) -> PlayerDock {
        if self.screen != crate::Screen::Home
            || (self.theater.active && self.theater_card().is_none())
        {
            return PlayerDock::Bar;
        }
        if self.bar_lift_eligible() {
            return PlayerDock::Lifted;
        }
        match self.docked_face() {
            PlayerFace::Bar => PlayerDock::Bar,
            PlayerFace::Card => PlayerDock::Card,
            PlayerFace::ShortCard => PlayerDock::ShortCard,
        }
    }

    /// Whether the bar is lifted wherever the pane grid is drawn: the
    /// setting is on and the layout lifts it ([`Self::layout_lifts_bar`]).
    /// The grid's own question, so it never reads `layout_active` (which
    /// reads the grid's fit): the player bar's grid height, its dock and its
    /// pane's room follow it.
    pub(crate) fn grid_bar_lifted(&self) -> bool {
        self.settings.player_bar_over_cover && self.layout_lifts_bar()
    }

    /// Whether the layout takes the bar onto a cover: it HOLDS one of
    /// [`COVER_HOSTS`] (behind a tab or a collapsed square counts) and no
    /// Now Playing Card pane. That pane is a place the user chose for the
    /// card, so the card stays in it beside any cover; a Player Bar pane is
    /// the bar's dock and still gives the bar up to the cover.
    fn layout_lifts_bar(&self) -> bool {
        !self.layout.holds_card()
            && COVER_HOSTS
                .into_iter()
                .any(|kind| self.layout.pane_of(kind).is_some())
    }

    /// Whether the bar is lifted right now: the setting is on, the screen is
    /// Home outside Theater Mode, and the screen state holds a cover host.
    /// With the panes drawn that is [`Self::grid_bar_lifted`]; where one view
    /// fills the content area (the classic layout, a window too small for the
    /// panes, a view zoomed over them) it is the Queue's artwork column,
    /// with room for the player on it ([`Self::classic_queue_hosts`]).
    ///
    /// The classic Albums column does not host while a Browsing Art pane
    /// following Albums does: a pane is a placement the user chose and it
    /// stays put across views, while the classic column comes and goes with
    /// its view, so the bar would dock and lift at every view switch.
    pub(crate) fn bar_lift_eligible(&self) -> bool {
        self.settings.player_bar_over_cover && self.screen_can_lift_bar()
    }

    /// [`Self::bar_lift_eligible`] less the setting: what the screen state
    /// says, which [`Self::bar_would_host`] asks too.
    fn screen_can_lift_bar(&self) -> bool {
        if self.screen != crate::Screen::Home || self.theater.active {
            return false;
        }
        if self.layout_active() {
            return self.layout_lifts_bar();
        }
        self.classic_queue_hosts()
    }

    /// Whether the Queue fills the content area alone (not the Ctrl+E split)
    /// with an artwork column beside its list that has room for the player.
    /// Without one the player stays docked: lifted it would only come up from
    /// the window's bottom edge, with no cover to say so. The column's place
    /// comes from the settings and the window's size alone
    /// (`lowered_list_width`), so docking the player never moves it.
    fn classic_queue_hosts(&self) -> bool {
        self.current_view == View::Queue
            && !self.split_view_active()
            && theme::artwork_column_mode() != ArtworkColumnMode::Never
            && self.queue_artwork_rect().is_some()
            && self.host_roomy(BarHost::QueueArtwork)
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
            return self.classic_queue_hosts().then_some(BarHost::QueueArtwork);
        }
        COVER_HOSTS.into_iter().find_map(|kind| {
            // Shown: its tab is up and it is not a square without room.
            if !self.layout.has(kind) {
                return None;
            }
            let host = BarHost::Pane(self.layout.pane_of(kind)?, kind);
            self.host_roomy(host).then_some(host)
        })
    }

    /// Whether `host` has room for what Over the Cover draws on it: the
    /// bar's width and height on the host ([`Self::roomy`]), or for the
    /// Card style the card on the host's COVER ([`Self::cover_fits_card`]):
    /// the card is narrower than the bar and sits on the cover, so it takes
    /// covers the bar passes over, and leaves a short one the bar would sit
    /// on.
    ///
    /// It reads the style alone, not the setting: with Over the Cover off,
    /// [`Self::bar_would_host`] names the cover the style in force would
    /// take once it is on, for the menus' door in.
    fn host_roomy(&self, host: BarHost) -> bool {
        if self.effective_over_cover_style() == OverCoverStyle::Card {
            Self::cover_fits_card(self.host_cover_rect(host))
        } else {
            Self::roomy(self.lifted_bar_host_rect(host))
        }
    }

    /// Whether the Now Playing card fits on `cover`: at least
    /// [`CARD_MIN_COVER_WIDTH`] wide, and as tall as the card with its
    /// gutter above and below.
    pub(super) fn cover_fits_card(cover: Rectangle) -> bool {
        cover.width >= CARD_MIN_COVER_WIDTH && crate::widgets::cover_card::card_fits(cover.size())
    }

    /// The cover the lifted bar sits on right now, or would sit on with
    /// Over the Cover turned on: the menus of that cover list the setting
    /// (a second door to the one global value, on the cover the user sees
    /// the bar on). `None` where the bar would not be lifted, or would
    /// float.
    pub(crate) fn bar_would_host(&self) -> Option<BarHost> {
        if !self.screen_can_lift_bar() {
            return None;
        }
        self.lifted_bar_host()
    }

    /// Whether the pane showing `kind` is [`Self::bar_would_host`]'s cover.
    pub(crate) fn panel_could_host_bar(&self, kind: PanelKind) -> bool {
        matches!(self.bar_would_host(), Some(BarHost::Pane(_, host)) if host == kind)
    }

    /// Whether the classic Queue column is [`Self::bar_would_host`]'s cover:
    /// its menu then lists the Over the Cover row (and, with the setting on,
    /// the style).
    pub(crate) fn queue_column_lists_bar_over_cover(&self) -> bool {
        self.bar_would_host() == Some(BarHost::QueueArtwork)
    }

    /// Whether `rect` has room for the lifted bar.
    fn roomy(rect: Rectangle) -> bool {
        rect.width >= LIFTED_BAR_MIN_WIDTH
            && rect.height >= crate::widgets::player_bar::player_bar_height()
    }

    /// The classic Queue's artwork column, where it is drawn beside the list
    /// (the lowered layout: it runs the window's full height). `None` where
    /// the column is not drawn (Auto without room), or not beside the list (a
    /// stacked cover).
    fn queue_artwork_rect(&self) -> Option<Rectangle> {
        use crate::widgets::base_slot_list_layout::HORIZONTAL_ARTWORK_STRIPE;
        if self.current_view != View::Queue || !self.queue_has_artwork_panel() {
            return None;
        }
        let list = self.lowered_list_width()?;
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
        if self.host_shows_playing_cover(host) {
            LiftEdge::Bottom
        } else {
            LiftEdge::Top
        }
    }

    /// Whether `host` shows the playing song's cover: every host but
    /// Browsing Art following a library view, which shows the view's album.
    pub(crate) fn host_shows_playing_cover(&self, host: BarHost) -> bool {
        match host {
            BarHost::Pane(_, PanelKind::Artwork) => self.artwork_pane_shows_playing(),
            BarHost::Pane(..) | BarHost::QueueArtwork => true,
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

    /// Whether the lifted bar is drawn nowhere for now: in the layout
    /// editor while a pane is held by its title bar or a bar by its handle
    /// (either can drop on the cover), or while the cover's own body is a
    /// panel picker (choosing another panel, adding a tab). The bar's
    /// preview would cover the drop and the choices, and its dock keeps no
    /// room for it (the lift holds: `bar_place` is structural), so the view
    /// draws it in neither place. A picker on another pane leaves the
    /// preview on its cover.
    pub(crate) fn bar_withheld(&self) -> bool {
        if !self.layout.editing {
            return false;
        }
        let place = self.bar_place();
        if place == BarPlace::Docked {
            return false;
        }
        if self.lifted_pane().is_some() || self.layout.carrying.is_some() {
            return true;
        }
        let picking = |pane: Option<Pane>| match place {
            BarPlace::OverCover(BarHost::Pane(host, _)) => pane == Some(host),
            // No cover to cover: the floating bar shows only when brought
            // up, as outside the editor.
            BarPlace::OverCover(BarHost::QueueArtwork) | BarPlace::Floating | BarPlace::Docked => {
                false
            }
        };
        picking(self.layout.choosing_panel) || picking(self.layout.adding_tab)
    }

    /// Where the lifted bar is drawn right now, and on which edge of that
    /// box; `None` while the bar is docked or withheld
    /// ([`Self::bar_withheld`]).
    pub(crate) fn lifted_bar_box(&self) -> Option<(Rectangle, LiftEdge)> {
        if self.bar_withheld() {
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

    /// Where the Now Playing card is drawn (Over the Cover, style Card):
    /// on its host's cover, or floating at the bottom centre of the content
    /// column ([`Self::floating_bar_rect`]) where no cover has room for it.
    /// `None` while the bar is docked or withheld, or the style is Bar.
    pub(crate) fn cover_card_place(&self) -> Option<CardPlace> {
        if !self.cover_card_style() || self.bar_withheld() {
            return None;
        }
        let (host, area) = match self.bar_place() {
            BarPlace::Docked => return None,
            BarPlace::OverCover(host) => (Some(host), self.host_cover_rect(host)),
            BarPlace::Floating => (None, self.floating_bar_rect()),
        };
        Some(self.card_place_on(host, area))
    }

    /// Whether the card takes more off the pages than at the last settle, so
    /// their lists keep their cursors' rows clear of it. It is docked and was
    /// not: it has its band from pages that had the bar's height, or none, off
    /// them. Or the short card, at its dock or in its pane, is the tall one: a
    /// strip turned off leaves the window the room for it.
    pub(crate) fn card_takes_more_room(&self) -> bool {
        let docked = match self.card_site() {
            Some(CardSite::Dock(_)) => true,
            Some(CardSite::Pane(_)) => false,
            Some(CardSite::Cover(_) | CardSite::Theater(_)) | None => return false,
        };
        // By the form the window has: a pane is fitted to it only later.
        let grows = self.card_hold.seat.is_some_and(|(_, was)| was.is_low())
            && matches!(self.player_form(), PlayerForm::Tall);
        // Behind Theater Mode's card the pages have the docked one's band off
        // them already (`player_dock`).
        let docks =
            docked && !self.card_hold.at(CardSpot::Dock) && !self.card_hold.at(CardSpot::Theater);
        docks || grows
    }

    /// Where the Now Playing card is drawn right now: in Theater Mode, which
    /// hides every other place, lifted on its cover or
    /// floating, in a Now Playing Card pane, or docked in the bar's place;
    /// `None` where the player bar is drawn, or nothing is (the editor
    /// withholding the card). The one answer the drawing, the work its ground
    /// needs, its shape and its menus read. No two hold at once: a lifted bar
    /// keeps its home dock (`chrome_place`), so no pane draws the card then,
    /// and a card in its pane is not at the dock.
    pub(crate) fn card_site(&self) -> Option<CardSite> {
        self.theater_card()
            .map(CardSite::Theater)
            .or_else(|| self.cover_card_place().map(CardSite::Cover))
            .or_else(|| self.card_pane_rect().map(CardSite::Pane))
            .or_else(|| self.docked_card_rect().map(CardSite::Dock))
    }

    /// Where the card stands in the page's own layer (`standing_card_layer`):
    /// in its pane or at a dock. `None` while it is lifted, where the bar is
    /// drawn, and in the layout editor while a pane is held (the grid lights
    /// where it would drop, over the card) or the card's pane picks a panel
    /// in its place: the grid draws the card itself then, or leaves it out.
    pub(crate) fn standing_card(&self) -> Option<StandingCard> {
        let standing = match self.card_site()? {
            CardSite::Pane(card) => {
                let body = self.card_pane_body()?;
                let margin = self.card_margin_now()?;
                // A side on a gap keeps no margin of its own.
                let gap = |margin: f32| {
                    if margin > 0.0 {
                        0.0
                    } else {
                        crate::widgets::cover_card::DOCK_GAP
                    }
                };
                let (left, top) = (gap(margin.left), gap(margin.top));
                StandingCard {
                    card,
                    clip: Rectangle {
                        x: body.x - left,
                        y: body.y - top,
                        width: left + body.width + gap(margin.right),
                        height: top + body.height + gap(margin.bottom),
                    },
                }
            }
            CardSite::Dock(card) => StandingCard {
                card,
                clip: self.chrome_rect(Chrome::PlayerBar),
            },
            CardSite::Cover(_) | CardSite::Theater(_) => return None,
        };
        let own = self.layout.pane_of(PanelKind::NowPlayingCard);
        let picks = |pane: Option<Pane>| pane.is_some() && pane == own;
        let grids = self.lifted_pane().is_some()
            || picks(self.layout.choosing_panel)
            || picks(self.layout.adding_tab);
        (!grids).then_some(standing)
    }

    /// Where the Now Playing card is drawn while it is docked along an edge,
    /// the window's or a pane's, in window coordinates: inside the band the
    /// dock takes there. `None` while the player there is the bar, is
    /// lifted, or has a pane of its own.
    fn docked_card_rect(&self) -> Option<Rectangle> {
        match self.player_dock() {
            PlayerDock::Card | PlayerDock::ShortCard => {}
            PlayerDock::Bar | PlayerDock::Lifted => return None,
        }
        match self.chrome_place(Chrome::PlayerBar) {
            ChromePlace::Window(edge) | ChromePlace::Pane(_, edge) => Some(
                crate::widgets::cover_card::docked_in(self.chrome_rect(Chrome::PlayerBar), edge),
            ),
            ChromePlace::Panel(_) => None,
        }
    }

    /// The card on `area` over `host` (`None`: floating): the position in
    /// force there and the clip it gives. What
    /// [`Self::cover_card_place`] answers once it knows where the card goes,
    /// and what the theater icon measures against on a cover.
    fn card_place_on(&self, host: Option<BarHost>, area: Rectangle) -> CardPlace {
        let position = self.card_position_on(host);
        CardPlace {
            host,
            area,
            position,
            clip: crate::widgets::cover_card::card_clip(area, position),
        }
    }

    /// Where the card sits on `host` (`None`: floating), in force: the Card
    /// Position setting on a cover; Bottom hangs from the top edge on
    /// Browsing Art following a view, whose info pill and links sit at the
    /// bottom (Top and Middle stay clear of them); floating it keeps to the
    /// bottom of the content column, where at the top it would sit on the
    /// view's header and search field.
    pub(crate) fn card_position_on(&self, host: Option<BarHost>) -> CoverCardPosition {
        let Some(host) = host else {
            return CoverCardPosition::Bottom;
        };
        match (
            self.settings.player_bar_card_position,
            self.lifted_bar_edge(host),
        ) {
            (CoverCardPosition::Bottom, LiftEdge::Top) => CoverCardPosition::Top,
            (position, LiftEdge::Top | LiftEdge::Bottom) => position,
        }
    }

    /// The part of the Now Playing card on screen at `now`, in window
    /// coordinates: its resting place ([`CardPlace::rest`]) moved by the
    /// slide and cut to its clip (the cover, or its slot in the middle),
    /// which scissors it. `None` where no card is drawn; a card out
    /// of sight is a zero-height rect.
    pub(crate) fn cover_card_rect(&self, now: Instant) -> Option<Rectangle> {
        let place = self.cover_card_place()?;
        Some(cut_to_rows(
            place.slid(self.lifted_bar.offset(now)),
            place.clip,
        ))
    }

    /// The part of the card on screen at `now` that is also its resting
    /// place: where a pointer that never moved is on the card once it
    /// settles. The stopped-pointer re-test reads it, so a card that only
    /// passes over a parked pointer on its way in (the gutter under a
    /// Bottom card) never claims it.
    fn cover_card_rest_shown(&self, now: Instant) -> Option<Rectangle> {
        let place = self.cover_card_place()?;
        let shown = self.cover_card_rect(now)?;
        Some(cut_to_rows(shown, place.rest()))
    }

    /// How far up from the window's bottom edge the lifted bar or card
    /// reaches where the toast strip would sit on it, so the toast rides
    /// flush on its top as on a docked bar's (theater's 12 px gap showed a
    /// sliver of the list's row between the two); 0 otherwise. It is under
    /// the toast where, AT REST, it reaches into the band the toast takes
    /// above the floor (`TOAST_BAND`; a card on a cover's gutter leaves the
    /// toast its place under it) across the toast's own span
    /// (`bottom_chrome_span`: the classic layout's toast spans the list,
    /// beside the Queue's column). Judged at rest: a card judged where it
    /// slides passed through the band and dragged the toast up and dropped
    /// it; then the toast follows the slide.
    pub(crate) fn lifted_bar_on_window_bottom(&self) -> f32 {
        let floor = self.floating_bar_rect();
        let floor = floor.y + floor.height;
        let card = self.cover_card_style().then(|| self.cover_card_place());
        let rest = match card {
            // At rest wherever its position puts it: a Top or Middle card
            // reaches the band only on a short cover along the floor.
            Some(place) => place.map(|place| place.rest()),
            None => match self.lifted_bar_box() {
                // At rest the bar sits on its box's bottom edge.
                Some((host, LiftEdge::Bottom)) => Some(host),
                Some((_, LiftEdge::Top)) | None => None,
            },
        };
        let span = self.bottom_chrome_span();
        let Some(rest) = rest.filter(|rest| {
            rest.y + rest.height > floor - TOAST_BAND
                && rest.x < span.left + span.width
                && rest.x + rest.width > span.left
        }) else {
            return 0.0;
        };
        let Some(bar) = self
            .lifted_bar_rect(Instant::now())
            .filter(|bar| bar.height > 0.0)
        else {
            return 0.0;
        };
        // A Top card leaves through the cover's top edge, so the top of its
        // shown part sticks at the cover's top as it goes: the toast keeps
        // to the card's resting top until it is gone, then drops. Every
        // other card or bar goes down through its edge or slot, and the
        // toast rides down on its top.
        let top = match card.flatten().map(|place| place.position) {
            Some(CoverCardPosition::Top) => rest.y,
            Some(CoverCardPosition::Middle | CoverCardPosition::Bottom) | None => bar.y,
        };
        self.window.height - top
    }

    /// Tell the bars what the player does at its dock (`theme::player_dock`):
    /// a lifted bar takes no room, so every page grows by its height, and a
    /// Standard bar carries the metadata strip; a docked card takes its band.
    /// Returns whether that changed, which resizes every page.
    /// `LayoutState::player_dock` is this app's own record, so an app whose
    /// bar never leaves its dock never writes the flag.
    pub(crate) fn sync_bar_host(&mut self) -> bool {
        self.forget_hover_on_a_new_box();
        self.show_a_move_to_or_from_the_edge();
        self.show_a_new_card_position();
        self.close_the_cards_menus_once_it_goes();
        let (was, dock) = (self.layout.player_dock, self.player_dock());
        if dock == was {
            return false;
        }
        debug!(" [LAYOUT] the player at its dock: {was:?} -> {dock:?}");
        // A menu from the bar hangs where the bar was: nothing draws it where
        // the bar went, so nothing could dismiss it, and it came back with
        // the bar and held it up. Asked before the flag flips: the strip's
        // menu is the bar's only while the bar it leaves carries the strip.
        if self.bar_menu_open() {
            self.open_menu = None;
        }
        self.layout.player_dock = dock;
        theme::set_player_dock(dock);
        let lifted = dock == PlayerDock::Lifted;
        if !lifted && was != PlayerDock::Lifted {
            // Another face at the same dock: nothing below is about it.
            return true;
        }
        // The bar moved between its dock and a cover: whatever the pointer
        // was on, it is not this bar until the next move says so, and a press
        // held on the card was on another surface.
        self.lifted_bar.bar_hovered = false;
        self.lifted_bar.card_pressed = false;
        if lifted {
            // The bar just left its dock: show where it went.
            self.stamp_lifted_bar_activity();
        } else {
            // Docked, nothing steers the motion, so it rests hidden: the next
            // lift slides in, even one left up (Auto-Hide off) when it docked.
            self.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
                since: Instant::now(),
                from: 1.0,
            };
        }
        true
    }

    /// The card's two menus close once no card is drawn, on a cover, in its
    /// pane or at the dock (the bar docked, the style turned to Bar, the
    /// editor withholding it): nothing draws them then, so nothing could
    /// dismiss them, and `bar_menu_open` held the bar up. So does every menu
    /// that hangs from the card once it is drawn in another of its places
    /// ([`CardSpot`]): it stood where the card was. So does a song's menu once a station
    /// plays, the card's and, while the bar is lifted, the strip's: neither
    /// row has one for a station. The card's modes menu closes with its
    /// three dots, which go once every mode has a key. The bar's own menus stay while
    /// the bar draws them.
    fn close_the_cards_menus_once_it_goes(&mut self) {
        let card_menu = matches!(
            &self.open_menu,
            Some(OpenMenu::Context {
                id: ContextMenuId::CoverCard | ContextMenuId::CoverCardSong,
                ..
            })
        );
        let song_menu = match &self.open_menu {
            Some(OpenMenu::Context {
                id: ContextMenuId::CoverCardSong,
                ..
            }) => true,
            Some(OpenMenu::Context {
                id: ContextMenuId::Strip,
                ..
            }) => self.layout.player_dock == PlayerDock::Lifted,
            _ => false,
        };
        let card = self.card_site();
        let on_station = self.active_playback.is_radio();
        let modes_menu_went = matches!(self.open_menu, Some(OpenMenu::PlayerModes))
            && card.is_some_and(|site| {
                !crate::widgets::cover_card::has_modes_menu(
                    site.room(),
                    self.settings.player_bar_card_keys,
                    on_station,
                )
            });
        // A card in a pane or at the dock opens the bar's menu.
        let from_the_card = card_menu
            || matches!(
                &self.open_menu,
                Some(
                    OpenMenu::PlayerModes
                        | OpenMenu::Context {
                            id: ContextMenuId::PlayerBar,
                            ..
                        }
                )
            );
        // The bar in the card's place draws those two itself.
        let card_moved = self.card_hold.seat.is_some()
            && card.is_some_and(|site| !self.card_hold.at(site.spot()));
        if (card_menu && card.is_none())
            || (from_the_card && card_moved)
            || (song_menu && on_station)
            || modes_menu_went
        {
            self.open_menu = None;
        }
    }

    /// Hold the card's keys where they are while the pointer rests on it
    /// (Only Active): a key whose mode goes off stays, unlit, so a second
    /// press there is on the same mode, and one that comes takes the next
    /// free seat ([`HeldKeys`](crate::widgets::player_bar::HeldKeys)). Until
    /// the pointer leaves the card, not the keys alone: a column that closed
    /// as it left them for the heart slid the heart from under it. A drag
    /// that began on the card, and a menu that hangs from it, hold them past
    /// that: the slider or the menu's button would slide too.
    pub(crate) fn hold_the_cards_keys(&mut self) {
        use nokkvi_data::types::player_settings::CoverCardKeys;
        let seat = self.card_site().map(|site| (site.spot(), site.room()));
        let was = self.card_hold.seat;
        let same_widget = match (seat, was) {
            (Some((spot, _)), Some((was, _))) => spot.same_widget(was),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        if !same_widget {
            self.card_hold = crate::state::CardHold::default();
            // Theater Mode's bar sends no leave either as a card takes its
            // place, or a card's exit icon as the bar does.
            self.theater.bar_hovered = false;
            self.theater.corner_hovered = false;
        } else if seat.map(|(_, room)| room) != was.map(|(_, room)| room) {
            self.card_hold.keys = None;
        }
        self.card_hold.seat = seat;
        let holds = self.card_hold.over
            || self.card_hold.pressed
            || (self.card_hold.keys.is_some() && self.bar_menu_open());
        if !holds || self.settings.player_bar_card_keys != CoverCardKeys::OnlyActive {
            self.card_hold.keys = None;
            return;
        }
        let on = crate::widgets::player_bar::lit_card_modes(&self.player_bar_data(None));
        match &mut self.card_hold.keys {
            Some(held) => held.admit(on),
            None => self.card_hold.keys = Some(crate::widgets::player_bar::HeldKeys::new(on)),
        }
    }

    /// The lifted bar moved between a cover and the bottom edge (the cover
    /// went behind a tab or came back, the window narrowed past the bar's
    /// width): show where it went for [`HIDE_DELAY`], as the lift does.
    /// Floating, the bar is otherwise out of sight with nothing on screen to
    /// say it is there. A move between two covers, or the Browsing Art edge
    /// flipping with the view, is no such move: the user knows the cover.
    fn show_a_move_to_or_from_the_edge(&mut self) {
        let floating = match self.bar_place() {
            BarPlace::Docked => None,
            BarPlace::OverCover(_) => Some(false),
            BarPlace::Floating => Some(true),
        };
        if let (Some(was), Some(now)) = (self.lifted_bar.last_floating, floating)
            && was != now
        {
            self.stamp_lifted_bar_activity();
        }
        self.lifted_bar.last_floating = floating;
    }

    /// The Card Position setting changed while the card sits on a cover, by
    /// any route (Settings, the card's own menu, whose pick closes the menu,
    /// a hand edit of config.toml): the card moves at once, and shows where
    /// it went for [`HIDE_DELAY`]. Detected here, not hooked. Recorded only
    /// while a card sits on a cover (`None` otherwise), and shown only on a
    /// change between two recorded values: the settle runs on the shipped
    /// settings before the user's load, so a first value would read Bottom
    /// and show a Top card at launch, and a change under the Bar style
    /// would bring the bar up. The card coming back to a cover shows itself
    /// (`show_a_move_to_or_from_the_edge`), and Browsing Art's edge
    /// flipping with the view is no new setting.
    fn show_a_new_card_position(&mut self) {
        let position = self
            .cover_card_place()
            .and_then(|place| place.host)
            .map(|_| self.settings.player_bar_card_position);
        if let (Some(was), Some(now)) = (self.lifted_bar.last_card_position, position)
            && was != now
        {
            self.stamp_lifted_bar_activity();
        }
        self.lifted_bar.last_card_position = position;
    }

    /// The bar's box moved (another host, the editor opening, a tab brought
    /// up over its cover, the window resized) with no pointer move: the
    /// pointer was on the bar where it was drawn, which says nothing of
    /// where it is now, and a stale hover would hold it up on the new box.
    fn forget_hover_on_a_new_box(&mut self) {
        let drawn = self.lifted_bar_box().map(|(area, edge)| LiftedBox {
            area,
            top: edge == LiftEdge::Top,
            card: self.cover_card_place().map(|place| place.position),
        });
        if drawn != self.lifted_bar.last_box {
            self.lifted_bar.bar_hovered = false;
            self.lifted_bar.last_box = drawn;
        }
    }

    /// Whether `pane` is a Player Bar pane that steps aside while the bar is
    /// lifted: it shows the panel with no other tab and nothing docked on it
    /// (a navigation docked there would go with it). A Now Playing Card pane
    /// never does: the layout lifts nothing while it holds one
    /// ([`Self::layout_lifts_bar`]).
    /// It is given no size and listed in `LayoutState::collapsed`, like a
    /// square pane without room, so its neighbours take the space. Never
    /// under the open editor, where it is drawn short with a hint so it can
    /// be removed or kept for when the setting is off.
    pub(crate) fn bar_pane_steps_aside(&self, pane: Pane) -> bool {
        self.grid_bar_lifted()
            && self
                .layout
                .grid
                .get(pane)
                .is_some_and(|kind| *kind == PanelKind::PlayerBar)
            && self.layout.tabs(pane).is_none()
            && !self.pane_carries_chrome(pane)
    }
}

/// How long the lifted bar stays once the pointer leaves its host (floating:
/// the catch strip and the bar). Short, so a bar over a list gives the rows
/// back at once; a playback action's hold is never cut by it.
pub(crate) const LEAVE_DELAY: Duration = Duration::from_millis(400);

/// The strip along the bottom of a floating bar's box that brings it up
/// (logical px): the window's bottom edge, or the top of a navigation bar
/// along it.
pub(crate) const CATCH_STRIP: f32 = 6.0;

/// The band the toast strip takes above the floor (`floating_bar_rect`'s
/// bottom: its line at iced's 1.3 line height, its padding and border, with
/// a little air): a card or bar whose bottom, at rest, reaches into it sits
/// under a toast.
pub(crate) const TOAST_BAND: f32 = TOAST_HEIGHT + 4.0;

/// How high the toast strip is.
pub(crate) const TOAST_HEIGHT: f32 = {
    use crate::app_view::{TOAST_BORDER, TOAST_PAD_Y, TOAST_TEXT_SIZE};
    TOAST_TEXT_SIZE * 1.3 + 2.0 * (TOAST_PAD_Y + TOAST_BORDER)
};

/// Where the Bar style's lifted bar is at slide `offset` (0 shown, 1 hidden)
/// on `host`, whole and in window coordinates: on its edge, moved its own
/// height past it as it hides. The layer draws it there and the pointer's
/// tests read its part inside the host ([`Nokkvi::lifted_bar_rect`]), so the
/// two never drift (the card's twin is `cover_card::card_slid_rect`).
pub(crate) fn bar_slid_rect(host: Rectangle, edge: LiftEdge, offset: f32) -> Rectangle {
    let height = crate::widgets::player_bar::player_bar_height();
    let y = match edge {
        LiftEdge::Bottom => host.y + host.height - height + offset * height,
        LiftEdge::Top => host.y - offset * height,
    };
    Rectangle {
        x: host.x,
        y,
        width: host.width,
        height,
    }
}

/// Per-frame step (from the frame tick): flip the lifted bar when its target
/// changed. The only place it flips.
pub(crate) fn tick(app: &mut Nokkvi, now: Instant) {
    if app.layout.player_dock != PlayerDock::Lifted {
        return;
    }
    let target = app.lifted_bar_target(now);
    app.lifted_bar.steer(target, now);
    // The pointer brought the bar up (its hold from a move still runs) and
    // stopped where the bar slid in: it is on the bar now, and holds it as
    // a move there would. A pointer parked long before (a key brought the
    // bar up) is no aim at the bar and does not.
    if !app.lifted_bar.bar_hovered
        && app.lifted_bar.chrome.is_shown()
        && app
            .lifted_bar
            .pointer_until
            .is_some_and(|until| until > now)
        && let Some(pointer) = app.lifted_bar.pointer
        && app
            .stopped_pointer_rect(now)
            .is_some_and(|bar| bar.contains(pointer))
    {
        app.lifted_bar.bar_hovered = true;
    }
}

/// `rect`'s rows inside `within`'s (its x-range kept), zero-height where
/// none are.
fn cut_to_rows(rect: Rectangle, within: Rectangle) -> Rectangle {
    let top = rect.y.max(within.y);
    let bottom = (rect.y + rect.height).min(within.y + within.height);
    Rectangle {
        x: rect.x,
        y: top.min(bottom),
        width: rect.width,
        height: (bottom - top).max(0.0),
    }
}

impl Nokkvi {
    /// Whether the lifted bar should be on screen at `now`: never while the
    /// window is closed to the tray (no window draws it, and wanted up it
    /// would ask for frames none sends); always over a
    /// cover in the layout editor (its preview; a floating bar has no cover
    /// to preview, and forced up it would sit over the bottom of the panes
    /// being arranged) and with Auto-Hide off (whatever the focus, the
    /// pointer or the holds: a window on a second monitor keeps showing it);
    /// otherwise while the window has focus and the pointer is on the bar, a
    /// menu FROM the bar is open, the MilkDrop preset picker previews on the
    /// card, or an action or the pointer still holds it
    /// ([`LiftedBarState::held`]). Floating, Auto-Hide off changes nothing:
    /// always up, it would cover the bottom rows of a list that does not
    /// know it is there.
    ///
    /// [`LiftedBarState::held`]: crate::state::LiftedBarState::held
    pub(crate) fn lifted_bar_target(&self, now: Instant) -> bool {
        if self.tray_window_hidden {
            return false;
        }
        if (self.layout.editing || !self.settings.player_bar_over_cover_auto_hide)
            && matches!(self.bar_place(), BarPlace::OverCover(_))
        {
            return true;
        }
        self.window.focused
            && (self.lifted_bar.bar_hovered
                || self.lifted_bar.card_pressed
                || self.bar_menu_open()
                || self.preset_picker_previews_on_the_card()
                || self.lifted_bar.held(now))
    }

    /// The MilkDrop preset picker is open and the card's cover is where the
    /// centred preset plays: a hidden card draws nothing, and MilkDrop loads
    /// no preset while it is not drawn.
    fn preset_picker_previews_on_the_card(&self) -> bool {
        self.milkdrop.picker.is_some()
            && self
                .visualizer_slots(&self.visualizer_config.read())
                .card
                .is_some()
    }

    /// The left button went down (the window's press stream, captured or
    /// not): a press on the shown card holds it up until the release, so a
    /// seek or volume drag that leaves the card, the cover or the window
    /// never has it slide away under the pointer (a slider captures the
    /// moves while it drags, so the hover holds see none of them). The Card
    /// style only: the Bar style keeps its behaviour.
    pub(crate) fn lifted_bar_pressed(&mut self) {
        let now = Instant::now();
        self.lifted_bar.card_pressed = self.layout.player_dock == PlayerDock::Lifted
            && self.lifted_bar.chrome.is_shown()
            && self.cover_card_style()
            && self.lifted_bar.pointer.is_some_and(|pointer| {
                self.cover_card_rect(now)
                    .is_some_and(|card| card.contains(pointer))
            });
    }

    /// The left button came up: a press on the card holds it no longer, and
    /// after moves a widget captured (the volume slider, the Classic seek
    /// handle) the hover is tested where the drag ended, as a move there
    /// would. Untested, the card or bar stayed up on the hover from before
    /// the press until the hand next moved.
    pub(crate) fn lifted_bar_released(&mut self) {
        self.lifted_bar.card_pressed = false;
        if std::mem::take(&mut self.lifted_bar.captured_moves)
            && let Some(pointer) = self.lifted_bar.pointer
        {
            self.lifted_bar_pointer(pointer);
        }
    }

    /// A menu opened from the player bar is open: its modes kebab, its own
    /// right-click menu, the strip's song menu while the bar carries the
    /// strip, the app menu while the bar carries it, the Now Playing card's
    /// own menu and its song row's. Never just "a menu is
    /// open": the app menu is shared by three bars, and a list's menu must
    /// not hold the bar over the cover.
    ///
    /// Exhaustive on purpose, where widgets-overlays.md has menus held by
    /// surface go through `OpenMenu::anchor()`: `MenuAnchor::Chrome` is
    /// every bar's (the navigation's too), and this is the player bar's
    /// alone, so a new menu says here whether it hangs from the bar.
    pub(crate) fn bar_menu_open(&self) -> bool {
        let Some(menu) = &self.open_menu else {
            return false;
        };
        match menu {
            OpenMenu::PlayerModes => true,
            OpenMenu::Hamburger => self.bar_has_app_menu(),
            OpenMenu::Context { id, .. } => match id {
                ContextMenuId::PlayerBar
                // The Now Playing card's own menu and its song row's.
                | ContextMenuId::CoverCard
                | ContextMenuId::CoverCardSong => true,
                ContextMenuId::Strip => theme::player_bar_strip_edge().is_some(),
                // The navigation's items and the content's rows and panels.
                ContextMenuId::NavTab(_)
                | ContextMenuId::NavMenuButton
                | ContextMenuId::NavPaneItem(_)
                | ContextMenuId::LibraryRow { .. }
                | ContextMenuId::QueueRow(_)
                | ContextMenuId::QueueAlbum(_)
                | ContextMenuId::SongsAlbum(_)
                | ContextMenuId::EditorRow(_)
                | ContextMenuId::RadioRow(_)
                | ContextMenuId::SimilarRow(_)
                | ContextMenuId::ArtworkPanel(_)
                | ContextMenuId::TheaterPanel
                | ContextMenuId::LayoutPanel(_) => false,
            },
            // The navigation's library picker and view button, and the views'
            // header menus.
            OpenMenu::LibrarySelector { .. }
            | OpenMenu::NavViews { .. }
            | OpenMenu::NavPaneMenu
            | OpenMenu::CheckboxDropdown { .. }
            | OpenMenu::CheckboxDropdownSimilar { .. }
            | OpenMenu::CheckboxDropdownPreview { .. }
            | OpenMenu::PlaylistsCreate { .. }
            | OpenMenu::QueueSync { .. }
            | OpenMenu::QueuePlaylist { .. }
            | OpenMenu::ToolbarMore { .. } => false,
        }
    }

    /// The part of the lifted bar on screen at `now`, in window coordinates
    /// (inside its box, on the box's edge); `None` while it is docked.
    /// For the Card style it is the card's ([`Self::cover_card_rect`]): the
    /// hover hold, the stopped-pointer re-test and the toasts read the
    /// card, not a strip as wide as its host.
    pub(crate) fn lifted_bar_rect(&self, now: Instant) -> Option<Rectangle> {
        if self.cover_card_style() {
            return self.cover_card_rect(now);
        }
        self.lifted_bar_style_rect(now)
    }

    /// What the stopped-pointer re-test in [`tick`] reads: the card's part
    /// on screen that is also its resting place
    /// ([`Self::cover_card_rest_shown`]); the bar's shown part.
    fn stopped_pointer_rect(&self, now: Instant) -> Option<Rectangle> {
        if self.cover_card_style() {
            return self.cover_card_rest_shown(now);
        }
        self.lifted_bar_style_rect(now)
    }

    /// [`Self::lifted_bar_rect`] for the Bar style.
    fn lifted_bar_style_rect(&self, now: Instant) -> Option<Rectangle> {
        let (host, edge) = self.lifted_bar_box()?;
        let bar = bar_slid_rect(host, edge, self.lifted_bar.offset(now));
        let top = bar.y.max(host.y);
        let bottom = (bar.y + bar.height).min(host.y + host.height);
        Some(Rectangle {
            x: host.x,
            y: top,
            width: host.width,
            height: (bottom - top).max(0.0),
        })
    }

    /// Where Theater Mode's corner icon sits on the cover `host`: `Some(rise)`,
    /// that far above the cover's corner (how far the lifted bar reaches up
    /// from the cover's bottom right now; 0 while the bar is docked, on
    /// another host or on the top edge), or `None` while the bar sits on
    /// this cover's bottom edge and is down. The icon goes with the bar
    /// there: left in the corner, it would sit where the bar slides in on
    /// the next move, so a click aimed at it would land on the bar's volume
    /// or kebab (seen live). It comes back with the bar, already above it.
    /// The card moves it only where it covers it
    /// ([`Self::theater_corner_rise_over_card`]).
    ///
    /// The icon sits on the COVER's corner: a Native cover is a centred
    /// `min(w, h)` square, which in a host taller than wide ends
    /// [`Self::cover_gap_below`] above the host's bottom. A bar that never
    /// reaches that corner leaves the icon in it; one that does pushes it up
    /// by the part that overlaps.
    pub(crate) fn theater_corner_rise(&self, host: BarHost) -> Option<f32> {
        if self.bar_place() != BarPlace::OverCover(host) {
            return Some(0.0);
        }
        // The card's own rule, at whatever position it sits.
        if self.cover_card_style() {
            return self.theater_corner_rise_over_card(host);
        }
        if self.lifted_bar_edge(host) != LiftEdge::Bottom {
            return Some(0.0);
        }
        let gap = self.cover_gap_below(host);
        if gap >= crate::widgets::player_bar::player_bar_height() {
            return Some(0.0);
        }
        self.lifted_bar_rect(Instant::now())
            .map(|bar| bar.height)
            .filter(|shown| *shown > 0.0)
            .map(|shown| (shown - gap).max(0.0))
    }

    /// [`Self::theater_corner_rise`] under the Now Playing card: where the
    /// card at rest covers the icon's place in the cover's corner, the icon
    /// goes while the card is down and rides on the card's top while it
    /// shows (its corner inset above it); elsewhere (a cover wider than the
    /// card's cap, a card on a gutter under the icon) it stays in its
    /// corner, rise 0.
    fn theater_corner_rise_over_card(&self, host: BarHost) -> Option<f32> {
        use crate::widgets::theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET};
        let cover = self.host_cover_rect(host);
        let icon = Rectangle {
            x: cover.x + cover.width - CORNER_INSET - CORNER_BUTTON_SIZE,
            y: cover.y + cover.height - CORNER_INSET - CORNER_BUTTON_SIZE,
            width: CORNER_BUTTON_SIZE,
            height: CORNER_BUTTON_SIZE,
        };
        if self
            .card_place_on(Some(host), cover)
            .rest()
            .intersection(&icon)
            .is_none()
        {
            return Some(0.0);
        }
        // Above the card only while the icon and its insets fit between the
        // card's top and the cover's (a short cover leaves no room: the icon
        // goes, rather than squeezed to nothing).
        self.cover_card_rect(Instant::now())
            .filter(|card| card.height > 0.0)
            .map(|card| (cover.y + cover.height - card.y).max(0.0))
            .filter(|rise| rise + 2.0 * CORNER_INSET + CORNER_BUTTON_SIZE <= cover.height)
    }

    /// How far above the host's bottom edge its cover ends: the band under a
    /// Native cover's centred square in a host taller than wide; 0 for a
    /// cover that fills the host (Crop / Stretch, a stretched column) and
    /// for the hosts that draw no cover.
    fn cover_gap_below(&self, host: BarHost) -> f32 {
        let rect = self.lifted_bar_host_rect(host);
        let cover = self.host_cover_rect(host);
        (rect.y + rect.height - (cover.y + cover.height)).max(0.0)
    }

    /// Whether `host`'s picture fills it: false for a centred `min(w, h)`
    /// square (a Native cover, the classic column's square modes). A host
    /// that draws no cover of its own (Visualizer, Lyrics) counts as filled.
    /// Browsing Art following a view draws the view's picture at Cover Pane
    /// Fit (`artwork_view_parts`), whatever Cover Art says of the playing
    /// cover. A collage (a Genres or Playlists row of two albums or more, a
    /// Harbour playlist or genre) draws a centred square in any fit, which
    /// this does not know.
    fn host_cover_fills(&self, host: BarHost) -> bool {
        use crate::widgets::base_slot_list_layout::PanelShape;
        let shape = match host {
            BarHost::Pane(_, PanelKind::NowPlaying) => {
                self.playing_panel_shape(crate::update::layout::PlayingSurface::NowPlaying)
            }
            BarHost::Pane(_, PanelKind::Artwork) => match self.artwork_pane_subject() {
                Some(crate::state::ArtSubject::View(_)) => self.cover_pane_shape(),
                Some(crate::state::ArtSubject::Playing) | None => {
                    self.playing_panel_shape(crate::update::layout::PlayingSurface::Artwork)
                }
            },
            BarHost::Pane(..) => return true,
            BarHost::QueueArtwork => PanelShape::FollowColumnMode,
        };
        shape.fills()
    }

    /// The cover on `host` in window coordinates, the rect the Now Playing
    /// card sits on and rises inside: a Native cover is the host's centred
    /// `min(w, h)` square, any other fill the whole host.
    pub(crate) fn host_cover_rect(&self, host: BarHost) -> Rectangle {
        let rect = self.lifted_bar_host_rect(host);
        if self.host_cover_fills(host) {
            return rect;
        }
        let side = rect.width.min(rect.height);
        Rectangle {
            x: rect.x + (rect.width - side) / 2.0,
            y: rect.y + (rect.height - side) / 2.0,
            width: side,
            height: side,
        }
    }

    /// [`Self::theater_corner_rise`] for the pane showing `kind`.
    pub(crate) fn theater_corner_rise_on(&self, kind: PanelKind) -> Option<f32> {
        self.layout.pane_of(kind).map_or(Some(0.0), |pane| {
            self.theater_corner_rise(BarHost::Pane(pane, kind))
        })
    }

    /// The pointer moved to `position` (the window's cursor stream, which
    /// the app already receives for the cross-pane drag). Over the cover it
    /// brings the bar up and holds it [`HIDE_DELAY`] past its last move;
    /// leaving the cover cuts that to [`LEAVE_DELAY`]. Floating, the catch
    /// strip and the bar hold it [`LEAVE_DELAY`]. On the bar it holds.
    pub(crate) fn lifted_bar_pointer(&mut self, position: Point) {
        self.lifted_bar.pointer = Some(position);
        // This move's test answers for the captured ones before it.
        self.lifted_bar.captured_moves = false;
        if self.layout.player_dock != PlayerDock::Lifted {
            self.lifted_bar.bar_hovered = false;
            return;
        }
        let now = Instant::now();
        let Some((host, _)) = self.lifted_bar_box() else {
            self.lifted_bar.bar_hovered = false;
            return;
        };
        // The card lives on the cover (a Native cover's square, not the
        // pane's band around it), so the cover is what brings it up.
        let host = self.cover_card_place().map_or(host, |place| place.area);
        let on_bar = self.lifted_bar.chrome.is_shown()
            && self
                .lifted_bar_rect(now)
                .is_some_and(|bar| bar.contains(position));
        self.lifted_bar.bar_hovered = on_bar;
        if self.bar_place() == BarPlace::Floating {
            let floor = host.y + host.height;
            let in_catch = position.x >= host.x
                && position.x < host.x + host.width
                && position.y >= floor - CATCH_STRIP
                && position.y <= floor;
            if in_catch || on_bar {
                self.lifted_bar.stamp_pointer(now, LEAVE_DELAY);
            }
        } else if host.contains(position) {
            self.lifted_bar.stamp_pointer(now, HIDE_DELAY);
        } else {
            self.lifted_bar.cut_pointer(now, LEAVE_DELAY);
        }
    }

    /// The pointer moved to `position` while a widget captured the moves
    /// (a slider or a seek handle dragging): noted, not tested. A drag that
    /// leaves the bar is no aim away from it, so its hover and holds stay
    /// as they were until the release tests them where the drag ended
    /// ([`Self::lifted_bar_released`]).
    pub(crate) fn lifted_bar_pointer_captured(&mut self, position: Point) {
        self.lifted_bar.pointer = Some(position);
        self.lifted_bar.captured_moves = true;
    }

    /// The pointer left the window: the bar is not under it any more.
    pub(crate) fn lifted_bar_pointer_left(&mut self) {
        self.lifted_bar.pointer = None;
        self.lifted_bar.bar_hovered = false;
        self.lifted_bar.cut_pointer(Instant::now(), LEAVE_DELAY);
    }

    /// A playback action (a key, a click, MPRIS, the CLI): the bar comes up
    /// for [`HIDE_DELAY`] to show what changed. Harmless while docked.
    pub(crate) fn stamp_lifted_bar_activity(&mut self) {
        self.lifted_bar.stamp_activity(Instant::now(), HIDE_DELAY);
    }

    /// The window lost focus: every hold goes, and a menu from the bar
    /// closes (it would hang at the edge of a bar that slid away). The bar
    /// comes back on the next real activity, not on focus alone.
    pub(crate) fn lifted_bar_unfocused(&mut self) {
        self.lifted_bar.release();
        // Another window gets the release of a press still down.
        self.card_hold.pressed = false;
        if self.layout.player_dock == PlayerDock::Lifted && self.bar_menu_open() {
            self.open_menu = None;
        }
    }

    /// The window closed to the tray (both close paths): no frame comes to
    /// steer the bar until a window opens again, so it is let go as an
    /// unfocus lets it go and rests hidden, as on a dock. Left up with its
    /// target down, it counted as in motion and kept the tick at 10 Hz in
    /// the tray, and the next window opened with it up, to slide away on
    /// its first frame. Resting hidden also keeps a press that lands after
    /// the close (a menu item fires on the press) from holding the card.
    pub(crate) fn lifted_bar_window_closed(&mut self) {
        // The card's widget went with the window and sends no leave.
        self.card_hold = crate::state::CardHold::default();
        self.lifted_bar_unfocused();
        self.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
            since: Instant::now(),
            from: 1.0,
        };
    }

    /// Note what plays and what the bar's controls show: a new station, a
    /// new song while the bar names it (`theme::lifted_bar_names_song`; not
    /// an item after none, such as the first at a launch, nor a station's
    /// next ICY title), a
    /// play or pause, a mode turned on or off, the volume, brings the bar up
    /// for [`HIDE_DELAY`]. Run after every message, so every route is covered
    /// (a key, the bar, MPRIS, the CLI, a song ending) with no hook in any
    /// handler. Next and Previous stamp in their handlers: a skip shows the
    /// bar even while it names nothing.
    pub(crate) fn note_bar_changes(&mut self) {
        let face = BarFace {
            volume: self.settings.volume.to_bits(),
            playing: self.playback.playing,
            paused: self.playback.paused,
            random: self.modes.random,
            repeat: self.modes.repeat,
            repeat_queue: self.modes.repeat_queue,
            consume: self.modes.consume,
            autoplay: self.settings.autoplay_enabled,
        };
        if self.lifted_bar.face.is_some_and(|was| was != face) {
            self.stamp_lifted_bar_activity();
        }
        self.lifted_bar.face = Some(face);
        self.note_visualizer_mode();
        self.note_playing_item();
    }

    /// The visualizer's half of [`Self::note_bar_changes`]: a mode placed on
    /// the card is seen nowhere else, so stepping to it or away from it
    /// brings the card up.
    fn note_visualizer_mode(&mut self) {
        let now = self.settings.visualization_mode;
        let Some(was) = self.lifted_bar.visualizer.replace(now) else {
            return;
        };
        let on_the_card = |mode| {
            let cfg = self.visualizer_config.read();
            self.visualizer_slots_for(mode, &cfg).card.is_some()
        };
        if was != now && (on_the_card(was) || on_the_card(now)) {
            self.stamp_lifted_bar_activity();
        }
    }

    /// The song or station half of [`Self::note_bar_changes`].
    fn note_playing_item(&mut self) {
        let same = match (self.playing(), &self.lifted_bar.item) {
            (Playing::Song(song), Some(LiftedBarItem::Song(id))) => song.song_id == id,
            (Playing::Station(radio), Some(LiftedBarItem::Station(id))) => radio.station.id == *id,
            (Playing::Nothing, None) => true,
            (Playing::Song(_) | Playing::Station(_) | Playing::Nothing, _) => false,
        };
        if same {
            return;
        }
        let now_playing = match self.playing() {
            Playing::Song(song) => Some(LiftedBarItem::Song(song.song_id.to_owned())),
            Playing::Station(radio) => Some(LiftedBarItem::Station(radio.station.id.clone())),
            Playing::Nothing => None,
        };
        // A bar that names no song has nothing to announce on a new one
        // (the strip drawn elsewhere already says it); a station's name is
        // what the radio bar shows, so a new station always does.
        let announce = match &now_playing {
            // The card always names the song.
            Some(LiftedBarItem::Song(_)) => {
                self.cover_card_style()
                    || self.theater_card().is_some()
                    || theme::lifted_bar_names_song()
            }
            Some(LiftedBarItem::Station(_)) => true,
            None => false,
        };
        if self.lifted_bar.item.is_some() && announce {
            self.stamp_lifted_bar_activity();
        }
        self.lifted_bar.item = now_playing;
    }

    /// Whether the lifted bar is sliding or due to flip: a term of the
    /// frame demand (`frame.rs`).
    pub(crate) fn lifted_bar_in_motion(&self, now: Instant) -> bool {
        self.layout.player_dock == PlayerDock::Lifted
            && self.lifted_bar_box().is_some()
            && self.lifted_bar.in_motion(self.lifted_bar_target(now), now)
    }
}
