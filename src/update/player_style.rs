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
    pane_layout::{Chrome, PaneLayout, PanelKind, SavedLayout, SavedLayouts},
    player_settings::{OverCoverStyle, PlayerBarStyle, PlayerKeys, PlayerStyle},
};

use super::bar_over_cover::CardSite;
use crate::{
    Nokkvi,
    app_message::{LivePlayerSettings, Message},
    state::{LayoutPlace, PlayerText, PlayerTexts},
    theme,
};

/// The Player Style row of Settings. The key is the one the bar's own style
/// has always had: the card's half is a second one, written with it.
pub(super) const PLAYER_STYLE_KEY: &str = "general.player_bar_style";

/// The Over the Cover Style row of Settings.
pub(super) const OVER_COVER_STYLE_KEY: &str = "general.player_bar_over_cover_style";

/// The panel that is the player in `style`.
const fn panel_of(style: PlayerStyle) -> PanelKind {
    match style {
        PlayerStyle::Card => PanelKind::NowPlayingCard,
        PlayerStyle::Bar | PlayerStyle::MiniPlayer => PanelKind::PlayerBar,
    }
}

/// The style of a player a pane holds as `kind`. Which bar a Player Bar pane
/// shows is the bar's own key, under a pick of the card too.
const fn style_in_pane(kind: PanelKind, bar: PlayerBarStyle) -> PlayerStyle {
    match kind {
        PanelKind::NowPlayingCard => PlayerStyle::Card,
        _ => PlayerStyle::of_bar(bar),
    }
}

/// A layout a pick changes the player of, and what config.toml says of it.
#[derive(Debug, Clone)]
struct KeptLayout {
    place: LayoutPlace,
    panes: PaneLayout,
    /// The text as it was typed: `pane_layout`, or the saved layout's whole
    /// line. `None` where none stands for the panes (a `pane_layout` that
    /// can't be read, a layout kept nowhere).
    text: Option<String>,
}

/// The panes a text kept at `place` holds.
fn read_at(place: &LayoutPlace, text: &str) -> Option<PaneLayout> {
    match place {
        LayoutPlace::Saved(_) => SavedLayouts::read(text).map(|saved| saved.layout),
        LayoutPlace::Own | LayoutPlace::Screen => PaneLayout::parse(text).ok(),
    }
}

impl KeptLayout {
    /// This layout, which a pick leaves as it is: there is nothing to write.
    fn unchanged(self) -> Self {
        Self { text: None, ..self }
    }

    /// `panes` as this layout's text.
    fn write(&self, panes: &PaneLayout) -> String {
        match &self.text {
            // Its name as it is stored.
            Some(line) if matches!(self.place, LayoutPlace::Saved(_)) => SavedLayouts::read(line)
                .map_or_else(
                    || line.clone(),
                    |saved| {
                        SavedLayout {
                            layout: panes.clone(),
                            ..saved
                        }
                        .entry()
                    },
                ),
            Some(_) | None => panes.to_spec(),
        }
    }
}

impl Nokkvi {
    /// What the player is: the one answer the docked face, the Settings rows,
    /// the menus, the seek bar's look and `nokkvi status` follow. The kind of
    /// the pane that holds the player (behind a tab too), and the user's pick
    /// where none does. Never what is drawn right now: the bar standing in for
    /// a card with no room leaves the player a card.
    pub(crate) fn player_style(&self) -> PlayerStyle {
        match self.layout.bar_panel() {
            Some((_, kind)) => style_in_pane(kind, self.settings.player_bar_style),
            None => self.settings.player_style(),
        }
    }

    /// What Over the Cover brings up over a cover: the Now Playing card
    /// wherever the player is one, else the user's Over the Cover Style. The
    /// card reads past the stored style and does not change it; what writes it
    /// is a bar picked on a card's menu ([`Self::bar_over_cover_picked`]) and
    /// the way back from there.
    pub(crate) fn effective_over_cover_style(&self) -> OverCoverStyle {
        match self.player_style() {
            PlayerStyle::Card => OverCoverStyle::Card,
            PlayerStyle::Bar | PlayerStyle::MiniPlayer => self.settings.player_bar_over_cover_style,
        }
    }

    /// Whether the Now Playing card is up over a cover (or would be on the
    /// next move there), for a player that is the card or a bar.
    pub(super) fn card_is_lifted(&self) -> bool {
        matches!(self.card_site(), Some(CardSite::Cover(_)))
    }

    /// What the player on screen looks like, for the menu a right press on it
    /// opens: the card where Over the Cover shows one for a bar, else
    /// [`Self::player_style`].
    pub(super) fn style_on_screen(&self) -> PlayerStyle {
        if self.card_is_lifted() {
            PlayerStyle::Card
        } else {
            self.player_style()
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
        // The rows of a player only tried would take the cursor and an edit
        // off the one that is there.
        if !self.layout.only_tried {
            self.settings_page.config_dirty = true;
            self.refresh_settings_entries_if_dirty();
        }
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
    /// layout is gone. It holds in every layout the window switches between: a
    /// pane that holds the player holds the new one, in the same place, on
    /// screen and in each layout a size rule can bring up or go back to. Where
    /// the new one has no room on screen, in its pane or on its dock, nothing
    /// changes anywhere and a toast says what would help.
    pub(crate) fn pick_player_style(&mut self, style: PlayerStyle) -> Task<Message> {
        let guard = self.pane_guard();
        let before = self.settings.player_keys();
        let now = self.layout.layout();
        let (on_screen, others) = self.layouts_of_the_window();
        let mut ways_back = self.layout.player_texts.clone();
        self.pick_keys(style);
        let on_screen = self.with_player_picked(on_screen, before, style, &mut ways_back);
        let shown = self.as_on_screen(&on_screen.panes);
        let changed = shown != now;
        if changed {
            self.layout.set_layout(&shown);
        }
        self.sync_player_style();
        // Whether a cover takes the new player says how much room it needs.
        self.fit_panes();
        // One view with nothing pinned has no panes to lose.
        if guard.fitted && !self.layout.is_classic() && !self.layout_fits() {
            self.settings.set_player_keys(before);
            self.restore_layout(guard.saved);
            self.toast_warn(match style {
                PlayerStyle::Card => {
                    "No room for the card here. Make the window bigger, or its pane."
                }
                PlayerStyle::Bar => {
                    "No room for the bar here. Make the window bigger, or its pane."
                }
                PlayerStyle::MiniPlayer => {
                    "No room for the Mini Player here. Make the window bigger, or its pane."
                }
            });
            return Task::none();
        }
        let mut picked = vec![on_screen];
        for other in others {
            picked.push(self.with_player_picked(other, before, style, &mut ways_back));
        }
        self.layout.player_texts = ways_back;
        let panes = if changed {
            self.settle_changed_panes()
        } else {
            Task::none()
        };
        let stored = self.store_player_style(picked);
        Task::batch([panes, stored, self.over_cover_style_back(style)])
    }

    /// Back on the card (`style`), the Over the Cover Style a bar picked on it
    /// brought along ([`Self::bar_over_cover_picked`]) is what it was.
    fn over_cover_style_back(&mut self, style: PlayerStyle) -> Task<Message> {
        if style != PlayerStyle::Card {
            return Task::none();
        }
        match self.layout.over_cover_under_card.take() {
            Some(under) => self.write_over_cover_style(under),
            None => Task::none(),
        }
    }

    /// A bar was picked on a card, with Over the Cover on: it is a bar there
    /// too, on the cover on screen and on one the next layout brings up. Its
    /// stored style would have brought up the card in its place. `from` is what
    /// the player was: from the card itself, that style is kept for the way
    /// back.
    pub(super) fn bar_over_cover_picked(&mut self, from: PlayerStyle) -> Task<Message> {
        let stored = self.settings.player_bar_over_cover_style;
        if stored == OverCoverStyle::Bar {
            return Task::none();
        }
        let written = self.write_over_cover_style(OverCoverStyle::Bar);
        // After the write, which drops what an earlier pick kept.
        self.layout.over_cover_under_card = (from == PlayerStyle::Card).then_some(stored);
        written
    }

    /// A settings load brings `loaded`, before the app takes it: a key of the
    /// player it changes was set by hand (a pick has changed the app's own copy
    /// already), so nothing kept from under the card comes back over it.
    pub(super) fn player_keys_loaded(&mut self, loaded: &LivePlayerSettings) {
        let now = &self.settings;
        if loaded.player_bar_over_cover_style != now.player_bar_over_cover_style {
            self.layout.over_cover_under_card = None;
        }
        if loaded.player_keys() != now.player_keys() {
            self.layout.bar_under_card = None;
        }
    }

    /// The layouts the window switches between, each once: the one on screen,
    /// and apart from it the user's own and every saved one a size rule names.
    fn layouts_of_the_window(&self) -> (KeptLayout, Vec<KeptLayout>) {
        // The text that stands for `panes`: as typed while it says the same (a
        // divider can have moved since the last save).
        let text_of = |typed: &str, read: &PaneLayout, panes: &PaneLayout| {
            (read.to_spec() == panes.to_spec()).then(|| typed.to_string())
        };
        let panes = self.own_layout();
        let typed = &self.layout.saved_spec;
        let own = KeptLayout {
            place: LayoutPlace::Own,
            text: PaneLayout::parse(typed)
                .ok()
                .map(|read| text_of(typed, &read, &panes).unwrap_or_else(|| panes.to_setting())),
            panes,
        };
        let entries = &self.settings.saved_layouts;
        let line_of = |saved: &SavedLayout, panes: &PaneLayout| {
            let line = &entries[SavedLayouts::entry_of(entries, &saved.name)?];
            Some(text_of(line, &saved.layout, panes).unwrap_or_else(|| {
                SavedLayout {
                    layout: panes.clone(),
                    ..saved.clone()
                }
                .entry()
            }))
        };
        let saved = self.saved_layouts();
        let place = |saved: &SavedLayout| LayoutPlace::Saved(saved.name.to_lowercase());
        let on_screen = self.rules_layout_on_screen().and_then(|shown| {
            let stored = saved.get(&shown.name)?;
            Some(KeptLayout {
                place: place(stored),
                text: line_of(stored, &shown.layout),
                panes: shown.layout,
            })
        });
        let mut others: Vec<KeptLayout> = Vec::new();
        let on_screen = match (on_screen, &self.layout.auto.active) {
            (None, None) => own,
            (Some(rules), _) => {
                others.push(own);
                rules
            }
            (None, Some(_)) => {
                others.push(own);
                KeptLayout {
                    place: LayoutPlace::Screen,
                    panes: self.layout.layout(),
                    text: None,
                }
            }
        };
        for rule in self.layout_rules().iter() {
            let Some(named) = saved.get(&rule.layout) else {
                continue;
            };
            let place = place(named);
            if place != on_screen.place && others.iter().all(|other| other.place != place) {
                others.push(KeptLayout {
                    place,
                    text: line_of(named, &named.layout),
                    panes: named.layout.clone(),
                });
            }
        }
        (on_screen, others)
    }

    /// `kept` with the player in it as `style`, where a pane of it holds one
    /// that was another under the stored keys `before`. A style that was there
    /// before, with the layout unchanged since: its text to the letter, or
    /// the panes another layout that read the same had (a saved one brought up
    /// by its chip). Else the player at its own height, put into the text a
    /// person gave the layout where one is known: into one worked out, a height
    /// that is no longer the player's would stay. `ways_back` learns the text it
    /// had.
    fn with_player_picked(
        &mut self,
        kept: KeptLayout,
        before: PlayerKeys,
        style: PlayerStyle,
        ways_back: &mut Vec<PlayerTexts>,
    ) -> KeptLayout {
        let mut leaves = kept.panes.leaves().into_iter();
        let Some(held) = leaves.find(|leaf| leaf.is_player_bar()) else {
            return kept.unchanged();
        };
        let was = style_in_pane(held, before.1);
        if was == style {
            return kept.unchanged();
        }
        let text = kept.text.clone().unwrap_or_else(|| kept.panes.to_spec());
        let now = kept.panes.to_spec();
        let panes_of = |way: &PlayerTexts| {
            let had = way.of(was)?;
            Some((had.worked_out, read_at(&way.place, &had.text)?))
        };
        let reads_the_same =
            |way: &PlayerTexts| panes_of(way).is_some_and(|(_, panes)| panes.to_spec() == now);
        let here = ways_back.iter().position(|way| way.place == kept.place);
        let known = here.filter(|&at| reads_the_same(&ways_back[at]));
        // Its height is still a pick's own where nokkvi wrote the text and the
        // last pick, here or in the layout it reads as, left it as high: an
        // edit of other panes since is no height a person gave the player.
        let way = known.or_else(|| ways_back.iter().position(reads_the_same));
        let as_high = |at: usize| {
            panes_of(&ways_back[at]).is_some_and(|(worked_out, panes)| {
                let height = panes.player_height();
                worked_out && height.is_some() && height == kept.panes.player_height()
            })
        };
        let had = PlayerText {
            style: was,
            worked_out: kept.write(&kept.panes) == text
                && [way, here].into_iter().flatten().any(as_high),
            text,
        };
        // Spelled another way by hand since, it is the person's own.
        if let Some(at) = known {
            ways_back[at].set(had.clone());
        }
        let way = way.map(|at| ways_back[at].clone());
        let typed = |way: &PlayerTexts, wanted: &dyn Fn(PlayerStyle) -> bool| {
            let mut texts = way.texts.iter();
            let known = texts.find(|known| !known.worked_out && wanted(known.style))?;
            Some((known.clone(), read_at(&way.place, &known.text)?))
        };
        let back = way
            .as_ref()
            .and_then(|way| typed(way, &|known| known == style));
        let worked_out = back.is_none();
        let (panes, text_now) = match back {
            Some((had, panes)) if known.is_some() => (panes, had.text),
            Some((_, panes)) => {
                let text = kept.write(&panes);
                (panes, text)
            }
            None => {
                let from = way.as_ref().and_then(|way| typed(way, &|_| true));
                let (had, panes) = from.map_or_else(
                    || (was, kept.panes.clone()),
                    |(known, panes)| (known.style, panes),
                );
                let panes = self.with_player_at_its_height(&panes, had, before, style);
                let text = kept.write(&panes);
                (panes, text)
            }
        };
        let new = PlayerText {
            style,
            text: text_now.clone(),
            worked_out,
        };
        match known {
            Some(at) => ways_back[at].set(new),
            None => {
                ways_back.retain(|way| way.place != kept.place);
                ways_back.push(PlayerTexts {
                    place: kept.place.clone(),
                    texts: vec![had, new],
                });
            }
        }
        KeptLayout {
            place: kept.place,
            panes,
            text: kept.text.map(|_| text_now),
        }
    }

    /// `panes`, whose player is `had`, with `style` in its place at its own
    /// height. `before` are the stored keys from before the pick.
    fn with_player_at_its_height(
        &mut self,
        panes: &PaneLayout,
        had: PlayerStyle,
        before: PlayerKeys,
        style: PlayerStyle,
    ) -> PaneLayout {
        let now = self.settings.player_keys();
        let least = self.player_pane_least(panes, had.keys(before.1));
        let panes = panes.with_player(panel_of(style));
        match (least, self.player_pane_least(&panes, now)) {
            (Some(was), Some(now)) => panes.with_player_height(was, now),
            _ => panes,
        }
    }

    /// `panes`, the layout on screen as it is kept, as it is shown: with the
    /// view a nav tab opened in a pane of the rule's layout still in it.
    fn as_on_screen(&self, panes: &PaneLayout) -> PaneLayout {
        let adopted = self.layout.auto.adopted;
        adopted
            .and_then(|view| panes.adopting(view))
            .unwrap_or_else(|| panes.clone())
    }

    /// The two stored keys for a pick of `style`. A pick of the card leaves the
    /// bar's own key as it is, and puts back what it was under the card if the
    /// picks since then started there (the arrow keys go round by the Mini
    /// Player), so back on the card nothing is left behind.
    fn pick_keys(&mut self, style: PlayerStyle) {
        let bar = self.settings.player_bar_style;
        if style != PlayerStyle::Card {
            if self.settings.player_bar_card {
                self.layout.bar_under_card = Some(bar);
            }
        } else if let Some(under) = self.layout.bar_under_card.take() {
            self.settings.player_bar_style = under;
        }
        self.settings.pick_player_style(style);
    }

    /// Save a pick with the texts of the layouts it changed, in one write under
    /// one lock, and take the settings that leaves. Two writes would let the
    /// load after the first bring the old panes back.
    fn store_player_style(&mut self, picked: Vec<KeptLayout>) -> Task<Message> {
        let mut entries = self.settings.saved_layouts.clone();
        let mut spec = None;
        for kept in picked {
            match (&kept.place, kept.text) {
                (LayoutPlace::Own, text) => {
                    if self.layout.auto.active.is_some() {
                        self.layout.auto.return_to = Some(kept.panes);
                    }
                    spec = text
                        .filter(|text| *text != self.layout.saved_spec)
                        .map(|text| self.take_as_saved(text));
                }
                (LayoutPlace::Saved(name), Some(line)) => {
                    if let Some(at) = SavedLayouts::entry_of(&entries, name) {
                        entries[at] = line;
                    }
                }
                (LayoutPlace::Saved(_) | LayoutPlace::Screen, _) => {}
            }
        }
        let saved = (entries != self.settings.saved_layouts).then(|| {
            self.take_as_saved_lines(entries.clone());
            entries
        });
        let Some(shell) = self.app_service.as_ref() else {
            return Task::none();
        };
        let keys = self.settings.player_keys();
        let manager = shell.settings().settings_manager();
        let stored = {
            let mut manager = manager.blocking_lock();
            manager
                .set_player_keys(keys, spec, saved)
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
        let key = if self.card_is_lifted() && self.player_style() != PlayerStyle::Card {
            OVER_COVER_STYLE_KEY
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
