//! Navigation, search, and sort hotkey handlers

use iced::{
    Task,
    keyboard::{Key, key::Named},
};
use nokkvi_data::{audio, types::hotkey_config::HotkeyAction};
use tracing::{debug, trace};

use crate::{
    Nokkvi, View,
    app_message::{Message, NavigationMessage, OpenMenu, SlotListMessage, SplitViewMessage},
    theme,
    update::modals::ActiveModal,
    views, widgets,
    widgets::nav_bar::{NavFocus, NavView},
};

/// What a key does while the nav bar is highlighted ([`nav_focus_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavFocusKey {
    /// Highlight the next (`true`) or previous item.
    Move(bool),
    /// Open the highlighted item.
    Open,
    /// Drop the highlight and go back to the list.
    Leave,
    /// Nothing lies that way (above the top bar, left of the sidebar): stay.
    Stay,
}

/// The nav-highlight meaning of a named key, or `None` for a key it doesn't
/// own. The bar runs along the arrows that walk it: Left/Right on the top bar,
/// Up/Down on the sidebar; the arrow toward the list leaves. `far_edge` says
/// the pane layout docked the bar on the bottom edge (the top bar) or the
/// right edge (the sidebar), which turns "toward the list" around.
pub(crate) fn nav_focus_key(key: Named, side_nav: bool, far_edge: bool) -> Option<NavFocusKey> {
    let (back, forward, toward_list, away) = if side_nav {
        (
            Named::ArrowUp,
            Named::ArrowDown,
            Named::ArrowRight,
            Named::ArrowLeft,
        )
    } else {
        (
            Named::ArrowLeft,
            Named::ArrowRight,
            Named::ArrowDown,
            Named::ArrowUp,
        )
    };
    let (toward_list, away) = if far_edge {
        (away, toward_list)
    } else {
        (toward_list, away)
    };
    match key {
        k if k == back => Some(NavFocusKey::Move(false)),
        k if k == forward => Some(NavFocusKey::Move(true)),
        Named::Enter => Some(NavFocusKey::Open),
        k if k == toward_list || k == Named::Escape => Some(NavFocusKey::Leave),
        k if k == away => Some(NavFocusKey::Stay),
        _ => None,
    }
}

/// Where a bare Up/Down goes ([`Nokkvi::edit_value_route`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditValueRoute {
    /// Edit the focused Settings row.
    SettingsRow,
    /// Move the list (or the list of the modal on top).
    List,
    /// Do nothing: the view's search field is being typed in.
    Nothing,
}

/// The nav item that stands for `view`: its tab, Harbour's, or the
/// Queue tab for the views with no item of their own (Settings, the editor).
/// The bar may not draw it (a hidden tab): [`NavFocus::landing`] then picks
/// the item the highlight starts on.
fn nav_focus_for(view: View) -> NavFocus {
    crate::app_view::nav_item_of(view).unwrap_or(NavFocus::Tab(NavView::Queue))
}

/// The signed second offset one Seek key press asks for.
///
/// Pulled out of [`Nokkvi::handle_seek_step`] because the handler itself is
/// unobservable in tests — `test_app()` has no `AppService`, so the seek is
/// dropped before it touches any state, and a flipped sign would otherwise
/// pass every test in the suite.
pub(crate) fn seek_step_delta(step_secs: u32, forward: bool) -> f32 {
    let step = step_secs as f32;
    if forward { step } else { -step }
}

/// Which context owns Left/Right at this moment.
///
/// Both horizontal-arrow actions — the sort-mode cycle and the seek step —
/// consult this FIRST, so an arrow does the same thing whichever of the two
/// pairs the user pressed it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HorizontalArrowOwner {
    /// The Trawl modal is on top: the arrows step the focused tray control.
    TrawlTray,
    /// The Settings view: the arrows adjust the focused setting's value.
    SettingsEdit,
    /// A stop of the Stats page with something to go through sideways: its
    /// periods, tiles, bars and tabs. Its other rows seek like any list's.
    StatsStop,
    /// Nobody: the action does its own thing (cycle the sort, or seek).
    View,
}

impl Nokkvi {
    pub(crate) fn handle_clear_search(&mut self) -> Task<Message> {
        self.handle_back(false)
    }

    /// Escape, or a TV remote's Back (`remote`): back out of the innermost
    /// thing, one per press. With nothing left to back out of, the remote's
    /// Back goes up to the view tabs (Focus Navigation), as a TV app's Back
    /// does: a remote reaches them no other way when the desktop keeps the
    /// Menu key (Plasma Bigscreen opens its app switcher on it). The keyboard's
    /// Escape keeps reloading the view there.
    pub(crate) fn handle_back(&mut self, remote: bool) -> Task<Message> {
        trace!(" ClearSearch (Escape) hotkey pressed - unfocusing search");

        // An open overlay menu closes itself on a literal Escape
        // (`menu_dismiss`), which a remote's Back is not: close it here, first.
        if remote && self.open_menu.is_some() {
            self.open_menu = None;
            self.sfx_engine.play(audio::SfxType::Escape);
            return Task::none();
        }

        // The modal on top closes first, one per press, ahead of everything
        // under it: a roulette spin, a drag, Theater Mode, Settings' own
        // Escape (a dialog opened from Settings must cancel, not close the
        // drill-down behind it), and the view's search.
        if let Some(modal) = self.top_modal() {
            self.sfx_engine.play(audio::SfxType::Escape);
            return self.close_modal(modal);
        }

        // Escape during a roulette spin restores the original viewport
        // without auto-playing. The cancel handler fires its own Escape SFX
        // so we don't play it twice.
        if self.roulette.is_some() {
            return Task::done(Message::Roulette(
                crate::app_message::RouletteMessage::Cancel,
            ));
        }

        // Play escape sound
        self.sfx_engine.play(audio::SfxType::Escape);

        // Cancel active cross-pane drag first
        if self.cross_pane_drag.active.is_some() || self.cross_pane_drag.press_origin.is_some() {
            self.cancel_cross_pane_drag();
            return Task::none();
        }

        // Theater Mode leaves after every overlay above has had its Escape and
        // before anything below could act on the hidden view (Settings'
        // drill-down, the split view, the search).
        if self.theater.active {
            return self.exit_theater();
        }

        // Settings has its own Escape handling — must be checked before the
        // browsing panel block, because current_view_page() returns None for
        // Settings, making all is_none_or() guards pass true and silently
        // closing the browsing panel instead of exiting settings.
        if self.current_view == View::Settings {
            return Task::done(Message::Settings(views::SettingsMessage::Escape));
        }

        // The layout editor is a mode over the views: Escape leaves it before
        // it reaches the focused view's panel, expansion or search.
        if self.layout.editing {
            return self.handle_toggle_layout_editor();
        }

        // The panes are up and none shows the focused view (a layout without
        // a main pane): there is no list for Escape to back out of, and it
        // must not clear, collapse or reload one the window does not show.
        if !self.keyboard_has_list() {
            return Task::none();
        }

        // In playlist edit mode: Escape exits edit mode when search is empty
        // and no expansion is active (i.e. there's nothing else to dismiss).
        // In standalone browsing panel: Escape closes the panel.
        if self.browsing_panel.is_some() {
            let page = self.current_view_page();
            let search_empty = page.is_none_or(|p| p.common().search_query.is_empty());
            let not_expanded = page.is_none_or(|p| !p.is_expanded());
            let not_focused = page.is_none_or(|p| !p.common().search_input_focused);
            if search_empty && not_expanded && not_focused {
                if self.playlist_editor.is_some() {
                    return Task::done(Message::SplitView(SplitViewMessage::ExitEditMode));
                }
                return Task::done(Message::SplitView(SplitViewMessage::ToggleBrowsingPanel));
            }
        }

        // A view opened over the panes of a layout without a main pane gives
        // them back once it has nothing of its own left to back out of.
        let zoomed = self.main_view_zoomed();
        let one_songs_plays =
            self.current_view == View::History && self.history.one_song().is_some();
        let from_stats =
            (self.stats_return.as_ref()).is_some_and(|back| back.opened == self.current_view);
        if let Some(page) = self.current_view_page_mut() {
            // If there's an active multi-selection, Escape clears it first. Under
            // Show Plays a click's marker is none: clearing it shows nothing.
            let only_marked =
                (one_songs_plays || from_stats) && page.common().activation_batch().is_none();
            if !only_marked && !page.common().slot_list.selected_indices.is_empty() {
                page.common_mut().slot_list.clear_multi_selection();
                return Task::none();
            }

            // Opened from Stats: back there, whatever was opened with it. A
            // search made since makes the view the user's own.
            if from_stats && !page.common().search_input_focused {
                if page.common().search_query.is_empty() {
                    return self.go_back_to_stats();
                }
                self.stats_return = None;
                return self.handle_back(remote);
            }

            // If expansion is active, Escape collapses it first
            if page.is_expanded()
                && let Some(msg) = page.collapse_expansion_message()
            {
                return Task::done(msg);
            }
            // A focused search field is the thing Back leaves first. The field
            // lets go by itself only on a literal Escape, so a remote's Back
            // releases it here.
            let was_typing = page.common().search_input_focused;
            page.common_mut().search_input_focused = false;
            if remote && was_typing {
                return crate::update::components::unfocus_all();
            }
            // Then the History's Show Plays; a search in it stays.
            if one_songs_plays && !was_typing {
                return self.show_all_plays();
            }
            if zoomed {
                return self.unzoom_main_view();
            }
            if !remote || theme::is_none_nav() {
                // If search is empty, reload to ensure full list is shown
                if page.common().search_query.is_empty()
                    && let Some(msg) = page.reload_message()
                {
                    return Task::done(msg);
                }
                return Task::none();
            }
        } else if !remote || theme::is_none_nav() {
            return Task::none();
        }
        debug!(" [NAV] Remote Back with nothing left to back out of: highlighting the tabs");
        self.handle_focus_navigation()
    }

    /// Focus Navigation (default: a TV remote's Menu). Highlights the current
    /// view's nav item so the arrows can reach the other views: a remote has no
    /// pointer to aim and no number keys. Pressed again, the highlight goes.
    /// The None nav layout has no bar to highlight.
    pub(crate) fn handle_focus_navigation(&mut self) -> Task<Message> {
        if self.nav_focus.take().is_some() {
            debug!(" [NAV] Tab highlight dropped");
            self.sfx_engine.play(audio::SfxType::Escape);
            return Task::none();
        }
        if theme::is_none_nav() {
            // No bar by the setting, or a Navigation pane in a bar's place
            // (`theme::nav_in_pane`), whose items take no highlight.
            self.toast_info(if theme::nav_in_pane() {
                "No navigation bar to highlight: a Navigation pane is in its place"
            } else {
                "No navigation bar to highlight: Nav Layout is set to None"
            });
            return Task::none();
        }
        let Some(focus) = nav_focus_for(self.nav_focus_start()).landing(&self.nav_items()) else {
            self.toast_info(
                "Nothing to highlight: every tab and Harbour are hidden \
                 (Settings → Interface → Navigation)",
            );
            return Task::none();
        };
        // The view button shows the highlight itself, and its open menu would
        // take the arrows' Escape.
        if matches!(self.open_menu, Some(OpenMenu::NavViews { .. })) {
            self.open_menu = None;
        }
        self.nav_focus = Some(focus);
        debug!(" [NAV] Tabs highlighted on {:?}", self.nav_focus);
        self.sfx_engine.play(audio::SfxType::Tab);
        // A focused search field would keep the arrows for its caret.
        if let Some(page) = self.current_view_page_mut() {
            page.common_mut().search_input_focused = false;
        }
        crate::update::components::unfocus_all()
    }

    /// A key while the nav bar is highlighted: the arrows walk it, Enter opens
    /// the item, Escape or the arrow toward the list leaves. `None` when nothing
    /// is highlighted, or for a key the bar doesn't own; that key drops the
    /// highlight and runs as usual (Space still plays). Literal keys, like the
    /// rules editor's: this is spatial movement, and a remote's D-pad sends
    /// exactly these.
    pub(crate) fn nav_focus_key_intercept(
        &mut self,
        key: &Key,
        resolved_action: Option<HotkeyAction>,
    ) -> Option<Task<Message>> {
        let focus = self.nav_focus?;
        // A layout switched to None (Settings, a config reload) hid the bar.
        if theme::is_none_nav() {
            self.nav_focus = None;
            return None;
        }
        // Focus Navigation itself drops the highlight (its own handler).
        if resolved_action == Some(HotkeyAction::FocusNavigation) {
            return None;
        }
        let action = match key {
            Key::Named(named) => {
                nav_focus_key(*named, theme::is_side_nav(), self.nav_on_far_edge())
            }
            Key::Character(_) | Key::Unidentified => None,
        };
        let Some(action) = action else {
            debug!(" [NAV] {key:?} drops the tab highlight and runs as usual");
            self.nav_focus = None;
            return None;
        };
        debug!(" [NAV] {key:?} on the highlighted {focus:?}: {action:?}");
        match action {
            NavFocusKey::Move(forward) => {
                let next = focus.step(forward, &self.nav_items());
                if next != focus {
                    self.sfx_engine.play(audio::SfxType::Tab);
                }
                self.nav_focus = Some(next);
                Some(Task::none())
            }
            NavFocusKey::Open => {
                self.nav_focus = None;
                let view = match focus {
                    NavFocus::Tab(nav_view) => nav_view.into(),
                    NavFocus::Harbour => View::Harbour,
                };
                Some(self.update(Message::Navigation(NavigationMessage::SwitchView(view))))
            }
            NavFocusKey::Leave => {
                self.nav_focus = None;
                self.sfx_engine.play(audio::SfxType::Escape);
                Some(Task::none())
            }
            NavFocusKey::Stay => Some(Task::none()),
        }
    }

    /// Handle edit value up/down hotkey (default: bare ↑/↓).
    ///
    /// In Settings, routes to `SlotListUp`/`SlotListDown` which the toggle-cursor
    /// logic intercepts to enable/disable the cursored ToggleSet badge.
    /// Everywhere else the arrows move the list, as Tab / Backspace do, so a TV
    /// remote's D-pad (arrows and OK, no Tab) can scroll the library. A modal on
    /// top takes them even over Settings: the key gate only lets them through
    /// for a list-taking modal, and the slot-list routing hands them to it.
    pub(crate) fn handle_edit_value(&mut self, up: bool) -> Task<Message> {
        if let Some(volume) = self.theater_volume_key(up) {
            return volume;
        }
        match self.edit_value_route() {
            EditValueRoute::SettingsRow => {
                if up {
                    Task::done(Message::Settings(views::SettingsMessage::SlotListUp))
                } else {
                    Task::done(Message::Settings(views::SettingsMessage::SlotListDown))
                }
            }
            EditValueRoute::List => self.handle_slot_list_message(if up {
                SlotListMessage::NavigateUp
            } else {
                SlotListMessage::NavigateDown
            }),
            EditValueRoute::Nothing => Task::none(),
        }
    }

    /// Where a bare Up/Down goes. While the view's search field is focused
    /// they do nothing, as before they moved lists: Down would run Tab's "exit
    /// search" step, and the letters typed next would fire hotkeys (typing
    /// "Doors" sent Shift+D, Clear Queue; 2026-10-20 review).
    pub(crate) fn edit_value_route(&self) -> EditValueRoute {
        let modal_on_top = self.top_modal().is_some();
        if self.current_view == View::Settings && !modal_on_top {
            return EditValueRoute::SettingsRow;
        }
        if !modal_on_top
            && self
                .current_view_page()
                .is_some_and(|page| page.common().search_input_focused)
        {
            return EditValueRoute::Nothing;
        }
        EditValueRoute::List
    }

    /// Reveal the current view's auto-hide toolbar (pane-aware). Called by
    /// header-interacting hotkeys that alter toolbar content (sort cycle/toggle,
    /// focus search) so a keyboard-driven change surfaces the toolbar even when
    /// the cursor isn't on it. Center-on-playing deliberately does NOT call this
    /// — it only scrolls the list. No-op on views without a slot-list page
    /// (e.g. Settings).
    pub(crate) fn reveal_current_toolbar(&mut self) {
        if let Some(page) = self.current_view_page_mut() {
            page.common_mut().reveal_toolbar();
        }
    }

    /// Where a context already OWNS the horizontal arrows, hand them over.
    ///
    /// Both horizontal-arrow actions — the sort-mode cycle and the seek step —
    /// call this as their FIRST statement, so wherever the arrows edit
    /// something they keep editing it, whichever of the two pairs the user
    /// pressed. That is what lets the seek keys take the bare arrows without
    /// putting a modifier on Settings value editing or on the Trawl tray, and
    /// what keeps a user's rebinding of EITHER pair working in both places.
    ///
    /// INVARIANT: first statement, in every caller. One line lower and the
    /// OBSCURED background view behind the Trawl modal gets a stray Backspace
    /// SFX plus a stranded auto-hide toolbar reveal-lock. Hoisting the
    /// Settings branch up here is behaviour-preserving because the SFX line
    /// below already skips Settings and `reveal_current_toolbar` finds no
    /// slot-list page there (`view_page_mut` returns `None` for Settings).
    fn horizontal_arrow_context(&mut self, forward: bool) -> Option<Task<Message>> {
        match self.horizontal_arrow_owner() {
            HorizontalArrowOwner::TrawlTray => Some(self.handle_trawl_tray_cycle_value(forward)),
            HorizontalArrowOwner::SettingsEdit => Some(Task::done(Message::Settings(if forward {
                views::SettingsMessage::EditRight
            } else {
                views::SettingsMessage::EditLeft
            }))),
            HorizontalArrowOwner::StatsStop => Some(self.step_in_stats_stop(forward)),
            HorizontalArrowOwner::View => None,
        }
    }

    /// Which context owns the horizontal arrows right now. Pure, so the rule
    /// both actions obey is assertable without an `AppService`.
    pub(crate) fn horizontal_arrow_owner(&self) -> HorizontalArrowOwner {
        if self.modal_is_top(ActiveModal::Trawl) {
            HorizontalArrowOwner::TrawlTray
        } else if self.theater.active {
            // Theater hides the view, so a hidden Settings row never edits.
            HorizontalArrowOwner::View
        } else if self.current_view == View::Settings {
            HorizontalArrowOwner::SettingsEdit
        } else if self.stats_stop_has_a_sideways() {
            HorizontalArrowOwner::StatsStop
        } else {
            HorizontalArrowOwner::View
        }
    }

    /// Seek by the Seek Step setting. No SFX and no toolbar reveal: a held key
    /// repeats ~25 times a second, and neither the sound nor the reveal-lock
    /// would survive that.
    pub(crate) fn handle_seek_step(&mut self, forward: bool) -> Task<Message> {
        if let Some(task) = self.horizontal_arrow_context(forward) {
            return task;
        }
        self.handle_seek_relative(seek_step_delta(self.settings.seek_step_secs, forward))
    }

    pub(crate) fn handle_cycle_sort_mode(&mut self, forward: bool) -> Task<Message> {
        if let Some(task) = self.horizontal_arrow_context(forward) {
            return task;
        }
        // Play backspace navigation sound for combobox cycling (settings handles its own SFX)
        if self.current_view != View::Settings {
            self.sfx_engine.play(audio::SfxType::Backspace);
        }
        // Surface the auto-hide toolbar for the keyboard-driven sort change.
        self.reveal_current_toolbar();

        use widgets::view_header::SortMode;

        // Queue uses QueueSortMode (separate enum), handle it explicitly. The
        // focused list, not `current_view`: beside a focused browsing tab the
        // queue is only the host view.
        if self.current_target_view() == Some(View::Queue) {
            self.queue_page.common.search_input_focused = false;
            let target = next_queue_sort_target(
                self.queue_page.queue_sort_mode,
                self.queue_page.queue_sorted,
                forward,
            );
            debug!(
                "🔄 CycleSortMode (Queue): {:?} (sorted={}) -> {:?}",
                self.queue_page.queue_sort_mode, self.queue_page.queue_sorted, target
            );
            return Task::done(Message::Queue(views::QueueMessage::SortModeSelected(
                target,
            )));
        }

        // Standard views: use ViewPage trait dispatch
        let list = self.current_target_view();
        if let Some(page) = self.current_view_page_mut() {
            // INVARIANT: If this handler runs, text_input is NOT focused (it would have consumed arrow keys)
            // Clear stale flag from Escape-unfocused state
            page.common_mut().search_input_focused = false;
            if let Some(options) = page.sort_mode_options() {
                let current = page.common().current_sort_mode;
                let new_type = SortMode::cycle(current, options, forward);
                debug!(
                    "🔄 CycleSortMode ({:?}): {:?} -> {:?}",
                    list, current, new_type
                );
                return if let Some(msg) = page.sort_mode_selected_message(new_type) {
                    Task::done(msg)
                } else {
                    Task::none()
                };
            }
        }
        Task::none()
    }

    /// Shift+C: centre the playing item in the focused list.
    pub(crate) fn handle_center_on_playing(&mut self) -> Task<Message> {
        self.center_on_playing_in(self.current_target_view())
    }

    /// Centre the playing item in `target`'s list: a view, or the Similar tab
    /// for `None` (`current_target_view`'s terms).
    pub(crate) fn center_on_playing_in(&mut self, target: Option<View>) -> Task<Message> {
        trace!(" CenterOnPlaying in {target:?}");
        // Deliberately does NOT reveal the auto-hide toolbar: Shift+C only
        // scrolls the list to centre the playing track — it alters nothing in
        // the toolbar (unlike sort cycle / focus search), so surfacing it is
        // gratuitous. It also avoids stranding the 2.5s reveal window if the
        // user immediately focuses another OS window mid-reveal.

        // What plays (`Nokkvi::playing`), except in the Queue view, which
        // shows the queue's own song while a station plays (its cover, its
        // playing row), so its Shift+C centres that row.
        let playing = self.playing();
        let song = if target == Some(View::Queue) {
            self.queue_song()
        } else {
            playing.song()
        };
        let station_id = playing.station().map(|radio| radio.station.id.clone());
        let Some((song_id, entry_id)) = song.map(|song| (song.song_id.to_owned(), song.entry_id))
        else {
            if station_id.is_none() {
                trace!(" CenterOnPlaying: No current song playing");
                self.toast_info("No song is currently playing");
                return Task::none();
            }
            // A station is in the Radios list only.
            return match (target, station_id) {
                (Some(View::Radios), Some(station_id)) => self.center_radios_on(&station_id),
                _ => Task::none(),
            };
        };
        let playing_song = crate::update::components::PlayingSong {
            song_id: &song_id,
            entry_id,
        };

        // The queue's row for album_id/artist/genre fields (borrowing the
        // queue alone: the views below collapse their expansions)
        let current_queue_song = playing_song
            .position_in(&self.library.queue_songs)
            .and_then(|i| self.library.queue_songs.get(i));

        // Similar holds one answer, with nothing more to load: a song that
        // isn't in it has no row to centre.
        let Some(view) = target else {
            let songs = self.similar_songs.as_ref().map_or(&[][..], |s| &s.songs);
            let total = songs.len();
            let Some(i) = songs.iter().position(|s| s.id == song_id) else {
                return Task::none();
            };
            self.similar_page.common.clear_multi_selection();
            self.similar_page.common.handle_centre_offset(i, total);
            return center_dispatch(&self.similar_page, i);
        };

        let idx = match view {
            // The rows the Queue shows (the slot list is sized to a search's
            // matches), by the playing row's rule.
            View::Queue => playing_song.position_in(&self.filter_queue_songs()),
            View::Albums => {
                // Collapse any expansion before centering
                self.albums_page.expansion.clear();
                current_queue_song
                    .and_then(|qs| self.library.albums.iter().position(|a| a.id == qs.album_id))
            }
            View::Artists => {
                // Collapse any expansion before centering
                self.artists_page.expansion.clear();
                // By the row's artist id, as the find chain below looks for
                // it: its display name is a credit ("A & B") that names no
                // artist, and two artists can share a name.
                current_queue_song.and_then(|qs| {
                    self.library
                        .artists
                        .iter()
                        .position(|a| a.id == qs.artist_id)
                })
            }
            View::Songs => self.library.songs.iter().position(|s| s.id == song_id),
            View::Genres => current_queue_song.and_then(|qs| {
                self.library
                    .genres
                    .iter()
                    .position(|g| g.name.eq_ignore_ascii_case(&qs.genre))
            }),
            // A queue song plays: no station to centre.
            View::Radios => None,
            View::History => return self.center_history_on(&song_id),
            View::Playlists
            | View::Stats
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => {
                // No meaningful match for playlists, Stats, Harbour, settings, or the editor
                trace!(" CenterOnPlaying: No-op for {view:?} view");
                return Task::none();
            }
        };

        if let Some(i) = idx {
            debug!(" CenterOnPlaying: Found item at index {} in {:?}", i, view);
            // Directly set the viewport offset on the page's slot list.
            // We can't use SlotListMessage::SetOffset because that routes through
            // handle_select_offset (click-to-highlight) when stable_viewport is on.
            // CenterOnPlaying is a deliberate user action that must always scroll.
            // Set the offset directly, then dispatch the page's SlotListSetOffset so
            // the handler's post-update artwork loading code still runs (mini +
            // large artwork from disk cache, network fetch, pagination, etc.).
            //
            // Clear any active multi-selection first — CenterOnPlaying is a deliberate
            // navigation action and stale selected_indices would keep
            // `has_multi_selection` true, suppressing the center slot highlight.
            if let Some(page) = self.view_page_mut(view) {
                page.common_mut().clear_multi_selection();
            }
            // The row's number as drawn: Genres keeps an open genre, whose
            // albums count above the ones after it (Albums and Artists closed
            // theirs above).
            let (row, total) = match view {
                View::Queue => (i, self.filter_queue_songs().len()),
                View::Albums => (i, self.library.albums.len()),
                View::Artists => (i, self.library.artists.len()),
                View::Songs => (i, self.library.songs.len()),
                View::Genres => {
                    let genres = &self.library.genres;
                    let open = &self.genres_page.expansion;
                    (
                        open.flat_index_of_parent(i, genres, |g| &g.id),
                        open.flattened_len(genres),
                    )
                }
                View::Radios
                | View::History
                | View::Stats
                | View::Playlists
                | View::Harbour
                | View::Settings
                | View::PlaylistEditor => return Task::none(),
            };
            if let Some(page) = self.view_page_mut(view) {
                page.common_mut().handle_centre_offset(row, total);
            }
            // Dispatch phase: uniform via `slot_list_message` so the
            // per-view handler's artwork-loading code still runs.
            self.view_page(view)
                .map_or_else(Task::none, |page| center_dispatch(page, row))
        } else {
            // Item not in loaded buffer — start a center-only find chain that
            // clears the active search, restarts pagination from offset 0,
            // and walks the library until the playing item appears, then
            // centers it without dispatching FocusAndExpand. This avoids
            // overwriting the user's search query (the previous fallback
            // typed the item title into the search box).
            let Some(qs) = current_queue_song else {
                return Task::none();
            };
            debug!(
                " CenterOnPlaying: item not in loaded {:?} buffer — starting center-only find chain",
                view
            );
            let for_browsing_pane = self.focused_browsing_tab().is_some();
            let pending = match view {
                View::Albums => crate::state::PendingExpand::Album {
                    album_id: qs.album_id.clone(),
                    for_browsing_pane,
                },
                View::Artists => crate::state::PendingExpand::Artist {
                    artist_id: qs.artist_id.clone(),
                    for_browsing_pane,
                },
                View::Songs => crate::state::PendingExpand::Song {
                    song_id: song_id.clone(),
                    for_browsing_pane,
                },
                View::Genres => crate::state::PendingExpand::Genre {
                    genre_name: qs.genre.clone(),
                    for_browsing_pane,
                },
                View::Queue
                | View::Playlists
                | View::Radios
                | View::History
                | View::Stats
                | View::Harbour
                | View::Settings
                | View::PlaylistEditor => {
                    return Task::none();
                }
            };
            self.start_center_on_playing_chain(pending)
        }
    }

    /// Centre the Radios list on the station `station_id`, when it is among the
    /// rows shown (a search's matches), as the Queue does.
    fn center_radios_on(&mut self, station_id: &str) -> Task<Message> {
        let shown = self.filter_radio_stations();
        let total = shown.len();
        let row = shown.iter().position(|r| r.id == station_id);
        drop(shown);
        let Some(i) = row else {
            return Task::none();
        };
        debug!(" CenterOnPlaying: Found the station at index {i} in Radios");
        self.radios_page.common.clear_multi_selection();
        self.radios_page.common.handle_centre_offset(i, total);
        center_dispatch(&self.radios_page, i)
    }

    /// Close the open menu when it hangs from a view header's toolbar (the
    /// columns cog, the Playlists create menu, the queue's server sync:
    /// `MenuAnchor::Header`). Any other menu stays.
    pub(crate) fn close_header_menu(&mut self) {
        if self
            .open_menu
            .as_ref()
            .is_some_and(|menu| matches!(menu.anchor(), crate::app_message::MenuAnchor::Header(_)))
        {
            self.open_menu = None;
        }
    }

    pub(crate) fn handle_focus_search(&mut self) -> Task<Message> {
        trace!(" FocusSearch (/) hotkey pressed - focusing search field");
        // Trawl modal open — `/` returns the keyboard to its search field
        // (the complement of Tab-to-exit; without it a keyboard user who
        // tabbed into the list can't type again without the mouse). The tray
        // focus ring clears with it: the ring must never show while the
        // search field owns the arrow keys. This branch sits ABOVE the
        // toolbar reveal below — the modal's search field always renders, and
        // revealing the OBSCURED view's toolbar would strand a stateful
        // reveal-lock on it (same class as the tray branches' first-statement
        // rule in handle_cycle_sort_mode / handle_settings_category_motion).
        if self.modal_is_top(ActiveModal::Trawl)
            && let Some(state) = self.trawl.modal.as_mut()
        {
            state.search_input_focused = true;
            state.tray_cursor = None;
            return crate::widgets::focus_text_input(
                crate::widgets::trawl_modal::TRAWL_SEARCH_INPUT_ID,
            );
        }

        // The open menu closes, as a view key closes it: typing goes on
        // under it, and it lay over the results. One hanging from the header
        // must not outlive this: on a narrow Compact toolbar the search takes
        // the controls' room, and a dropdown left open would vanish with its
        // trigger while staying open in state, out of reach of the press that
        // dismisses it (and come back open when the controls do).
        self.open_menu = None;

        // Surface the auto-hide toolbar so the search field exists to receive
        // focus (the focus operation below targets a widget that only renders
        // while the toolbar is revealed). No-op for Settings (its own search).
        self.reveal_current_toolbar();

        // Stats has none.
        if self.current_target_view() == Some(View::Stats) {
            return Task::none();
        }

        // Settings has its own search — must be checked before current_view_page_mut()
        // which would incorrectly route to the browsing panel's page when it's open
        // with browser focus (same priority pattern as handle_clear_search).

        if self.current_view == View::Settings && self.settings_page.theme_sub_list.is_some() {
            // Theme picker is open — focus its search field
            return crate::widgets::focus_text_input(crate::views::settings::THEME_SEARCH_INPUT_ID);
        } else if self.current_view == View::Settings && self.settings_page.font_sub_list.is_some()
        {
            // Font picker is open — focus its search field
            return crate::widgets::focus_text_input(crate::views::settings::FONT_SEARCH_INPUT_ID);
        } else if self.current_view == View::Settings {
            // Toggle search overlay and focus the input
            let toggle = Task::done(Message::Settings(views::SettingsMessage::ToggleSearch));
            let focus =
                crate::widgets::focus_text_input(crate::views::settings::SETTINGS_SEARCH_INPUT_ID);
            return Task::batch([toggle, focus]);
        }

        if let Some(page) = self.current_view_page_mut() {
            let search_id = page.search_input_id();
            page.common_mut().search_input_focused = true;
            crate::widgets::focus_text_input(search_id)
        } else {
            Task::none()
        }
    }

    pub(crate) fn handle_toggle_sort_order(&mut self) -> Task<Message> {
        self.sfx_engine.play(audio::SfxType::Backspace);
        // Surface the auto-hide toolbar for the keyboard-driven sort change.
        self.reveal_current_toolbar();
        if let Some(page) = self.current_view_page() {
            let ascending = page.common().sort_ascending;
            debug!(
                "🔄 ToggleSortOrder ({:?}): {} -> {}",
                self.current_target_view(),
                if ascending { "ASC" } else { "DESC" },
                if !ascending { "ASC" } else { "DESC" }
            );
            Task::done(page.toggle_sort_order_message())
        } else {
            Task::none()
        }
    }
}

/// The message that lands a centred row on `page`: its slot-list handler then
/// loads the artwork the new offset shows.
fn center_dispatch(page: &dyn views::ViewPage, index: usize) -> Task<Message> {
    Task::done(
        page.slot_list_message(crate::widgets::SlotListPageMessage::SetOffset(
            index,
            iced::keyboard::Modifiers::default(),
        )),
    )
}

/// Pure: the queue sort mode a cycle-sort hotkey press should apply.
///
/// While unsorted with a *deterministic* remembered mode, the first press
/// applies it (the mode shown grayed as "Unsorted") rather than skipping ahead.
/// Otherwise — already sorted, or unsorted with `Random` remembered (re-applying
/// `Random` would only reshuffle and stay unsorted, looping forever) — it
/// advances to the adjacent mode in `QueueSortMode::all()` order.
fn next_queue_sort_target(
    current: views::QueueSortMode,
    sorted: bool,
    forward: bool,
) -> views::QueueSortMode {
    use views::QueueSortMode;

    if !sorted && current != QueueSortMode::Random {
        return current;
    }
    nokkvi_data::utils::cycle::cycle_wrapping(&QueueSortMode::all(), current, forward)
}

#[cfg(test)]
mod tests {
    use super::next_queue_sort_target;
    use crate::views::QueueSortMode;

    #[test]
    fn unsorted_deterministic_first_press_applies_remembered_mode() {
        assert_eq!(
            next_queue_sort_target(QueueSortMode::Title, false, true),
            QueueSortMode::Title
        );
        assert_eq!(
            next_queue_sort_target(QueueSortMode::Rating, false, false),
            QueueSortMode::Rating
        );
    }

    #[test]
    fn sorted_advances_to_adjacent_mode() {
        let all = QueueSortMode::all();
        let album_idx = all.iter().position(|m| *m == QueueSortMode::Album).unwrap();
        assert_eq!(
            next_queue_sort_target(QueueSortMode::Album, true, true),
            all[(album_idx + 1) % all.len()]
        );
        assert_eq!(
            next_queue_sort_target(QueueSortMode::Album, true, false),
            all[(album_idx + all.len() - 1) % all.len()]
        );
    }

    #[test]
    fn unsorted_random_remembered_advances_instead_of_reshuffling() {
        // Regression (review finding): unsorted + Random must NOT re-apply
        // Random (which would reshuffle and loop forever) — it advances to a
        // deterministic neighbor.
        assert_ne!(
            next_queue_sort_target(QueueSortMode::Random, false, true),
            QueueSortMode::Random,
            "forward press must not loop on Random"
        );
        assert_ne!(
            next_queue_sort_target(QueueSortMode::Random, false, false),
            QueueSortMode::Random,
            "backward press must not loop on Random"
        );
    }
}
