//! Player Style: what the player is (the Now Playing card, the bar or the Mini
//! Player), and the pick that changes it.
//!
//! Two questions, two answers. The pick is stored (`player_bar_card` beside
//! `player_bar_style`, `LivePlayerSettings::player_style`): what the player is
//! wherever no pane of the layout holds it. [`Nokkvi::player_style`] is what it
//! is now: a pane that holds the player says it, so a layout with a card pane
//! has the card everywhere, and a pick there changes the pane.

use iced::Task;
use nokkvi_data::types::{
    pane_layout::{Chrome, PanelKind},
    player_settings::{OverCoverStyle, PlayerStyle},
};

use super::{bar_over_cover::CardSite, layout::LayoutSave};
use crate::{Nokkvi, app_message::Message, theme};

/// The Player Style row of Settings. The key is the one the bar's own style
/// has always had: the card's half is a second one, written with it.
pub(super) const PLAYER_STYLE_KEY: &str = "general.player_bar_style";

/// The panel that is the player in `style`.
const fn panel_of(style: PlayerStyle) -> PanelKind {
    match style {
        PlayerStyle::Card => PanelKind::NowPlayingCard,
        PlayerStyle::Bar | PlayerStyle::MiniPlayer => PanelKind::PlayerBar,
    }
}

impl Nokkvi {
    /// What the player is: the one answer the docked face, the Settings rows,
    /// the menus, the seek bar's look and `nokkvi status` follow. The kind of
    /// the pane that holds the player (behind a tab too), and the user's pick
    /// where none does. Never what is drawn right now: the bar standing in for
    /// a card with no room, or Theater Mode's, leaves the player a card.
    pub(crate) fn player_style(&self) -> PlayerStyle {
        match self.layout.bar_panel() {
            Some((_, PanelKind::NowPlayingCard)) => PlayerStyle::Card,
            // Which bar a Player Bar pane shows is the bar's own key, under a
            // pick of the card too.
            Some(_) => PlayerStyle::of_bar(self.settings.player_bar_style),
            None => self.settings.player_style(),
        }
    }

    /// What Over the Cover brings up over a cover: the Now Playing card
    /// wherever the player is one, else the user's Over the Cover Style. The
    /// stored style is left as it is under the card, so a pick of a bar finds
    /// it again.
    pub(crate) fn effective_over_cover_style(&self) -> OverCoverStyle {
        match self.player_style() {
            PlayerStyle::Card => OverCoverStyle::Card,
            PlayerStyle::Bar | PlayerStyle::MiniPlayer => self.settings.player_bar_over_cover_style,
        }
    }

    /// Tell the theme which bar the player is, and an open Settings which rows
    /// it has. Returns whether the style changed, which resizes every page.
    /// `LayoutState::player_style` is this app's own record, as
    /// `LayoutState::player_dock` is.
    pub(crate) fn sync_player_style(&mut self) -> bool {
        let (style, in_pane) = (self.player_style(), self.layout.bar_panel().is_some());
        let changed = style != self.layout.player_style;
        if !changed && in_pane == self.layout.player_in_pane {
            return false;
        }
        self.layout.player_style = style;
        self.layout.player_in_pane = in_pane;
        if changed {
            theme::set_player_bar_style(style.bar().unwrap_or_default());
        }
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        changed
    }

    /// The panel the docked player becomes in a pane of its own, and how high
    /// that pane is for it to look as it did on its edge. The gap above a
    /// docked card is the gap between two panes there.
    pub(super) fn player_panel(&self) -> (PanelKind, f32) {
        let band = self.grid_chrome_height(Chrome::PlayerBar);
        match self.docked_face() {
            theme::PlayerFace::Bar => (panel_of(self.player_style()), band),
            theme::PlayerFace::Card | theme::PlayerFace::ShortCard => (
                PanelKind::NowPlayingCard,
                band - crate::widgets::cover_card::DOCK_GAP,
            ),
        }
    }

    /// Make the player `style`, whichever choice was lit: a pick is stored
    /// also where a pane already shows it, so it is still the player once that
    /// layout is gone. A pane that holds the player holds the new one, in the
    /// same place; where the new one has no room there, nothing changes and a
    /// toast says what would help.
    pub(crate) fn pick_player_style(&mut self, style: PlayerStyle) -> Task<Message> {
        let before = (
            self.settings.player_bar_card,
            self.settings.player_bar_style,
        );
        let guard = self.pane_guard();
        let was = self.player_pane_least();
        self.settings.pick_player_style(style);
        let mut panes = Task::none();
        if let Some(was) = was {
            let now = self.layout.layout();
            let mut swapped = now.with_player(panel_of(style));
            if swapped != now {
                self.layout.set_layout(&swapped);
            }
            // The least heights below are the new player's.
            self.sync_player_style();
            if let Some(least) = self.player_pane_least()
                && (least - was).abs() >= 1.0
            {
                swapped = swapped.with_player_height(was, least);
            }
            if swapped != now {
                self.layout.set_layout(&swapped);
                if guard.fitted && !self.layout_fits() {
                    (
                        self.settings.player_bar_card,
                        self.settings.player_bar_style,
                    ) = before;
                    self.restore_layout(guard.saved);
                    self.toast_warn(match style {
                        PlayerStyle::Card => {
                            "No room for the card in this pane. Make the pane bigger, or the window."
                        }
                        PlayerStyle::Bar => {
                            "No room for the bar in this pane. Make the pane bigger, or the window."
                        }
                        PlayerStyle::MiniPlayer => {
                            "No room for the Mini Player in this pane. Make the pane bigger, or \
                             the window."
                        }
                    });
                    return Task::none();
                }
                panes = self.settle_changed_panes();
            }
        }
        Task::batch([panes, self.store_player_style(style)])
    }

    /// Save a pick with the panes it changed, in one write under one lock, and
    /// take the settings that leaves. Two writes would let the load after the
    /// first bring the old panes back.
    fn store_player_style(&mut self, style: PlayerStyle) -> Task<Message> {
        let LayoutSave { saved, spec } = self.pane_layout_to_save();
        let Some(shell) = self.app_service.as_ref() else {
            return Task::none();
        };
        let manager = shell.settings().settings_manager();
        let stored = {
            let mut manager = manager.blocking_lock();
            manager
                .set_player_style(style, spec, saved)
                .map(|()| manager.get_player_settings())
        };
        match stored {
            Ok(settings) => self.handle_player_settings_loaded(settings),
            Err(e) => {
                tracing::warn!(" [SETTINGS] Saving the Player Style failed: {e:#}");
                self.toast_error("The Player Style could not be saved");
                Task::none()
            }
        }
    }

    /// The song menu's "Player Style…": Settings, open on that row. On a
    /// player that is a bar and comes up over the cover as the card, the row
    /// that says so: Player Style reads Bar already.
    pub(crate) fn show_player_style_row(&mut self) -> Task<Message> {
        // Settings already open behind Theater Mode would stay behind it.
        let leave = self.exit_theater();
        self.open_menu = None;
        let lifted = matches!(self.card_site(), Some(CardSite::Cover(_)));
        let key = if lifted && self.player_style() != PlayerStyle::Card {
            "general.player_bar_over_cover_style"
        } else {
            PLAYER_STYLE_KEY
        };
        let open = if self.current_view == crate::View::Settings {
            Task::none()
        } else {
            self.handle_switch_view(crate::View::Settings)
        };
        let data = self.build_settings_view_data();
        let interface = crate::views::settings::SettingsTab::Interface;
        if !self.settings_page.show_row(interface, key, &data) {
            tracing::warn!(" [SETTINGS] No Player Style row to open");
        }
        Task::batch([leave, open, Self::detail_pane_scroll_task()])
    }
}
