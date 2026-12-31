//! Slot list navigation handlers

use iced::Task;
use nokkvi_data::audio;
use tracing::debug;

use crate::{
    Nokkvi, View,
    app_message::{EditorMessage, Message, RouletteMessage, SlotListMessage},
    update::{editor::EditorTarget, list_target::ListTarget, modals::ActiveModal},
    views,
};

/// `message` with `generation` once a scrollbar drag has rested: the timer of
/// an earlier move no longer matches the list's scroll and does nothing.
pub(super) fn seek_settled_after(
    generation: u64,
    message: impl FnOnce(u64) -> SlotListMessage + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async { tokio::time::sleep(std::time::Duration::from_millis(150)).await },
        move |()| Message::SlotList(message(generation)),
    )
}

impl Nokkvi {
    /// Top-level slot list message dispatcher
    pub(crate) fn handle_slot_list_message(&mut self, msg: SlotListMessage) -> Task<Message> {
        // The list keys belong to the modal on top, ahead of a roulette spin
        // running under it. The two timers are the view's own bookkeeping,
        // not keys: they land whatever is open, or a modal opened mid-fade
        // would strand the scrollbar (or the post-seek artwork load).
        let is_key = match msg {
            SlotListMessage::NavigateUp
            | SlotListMessage::NavigateDown
            | SlotListMessage::SetOffset(_)
            | SlotListMessage::ActivateCenter
            | SlotListMessage::ActivateCenterShuffled
            | SlotListMessage::ToggleSortOrder => true,
            SlotListMessage::ScrollbarFadeComplete(..)
            | SlotListMessage::SeekSettled(..)
            | SlotListMessage::ListRests(..) => false,
        };
        if is_key && let Some(modal) = self.top_modal() {
            return self.handle_modal_list_key(modal, msg);
        }

        // Roulette in cruise: Enter is what stops the wheel and rolls the
        // landing target. Intercept here so the keypress never reaches the
        // page's ActivateCenter (which would play whatever is mid-spin in
        // the center slot). During the decel walk Enter is swallowed —
        // the spin is committed and the user shouldn't be able to fire a
        // play against a moving target.
        if let Some(state) = self.roulette.as_ref()
            && matches!(
                msg,
                SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled
            )
        {
            return if state.decel.is_none() {
                Task::done(Message::Roulette(RouletteMessage::Stop))
            } else {
                Task::none()
            };
        }

        match msg {
            SlotListMessage::NavigateUp => {
                let task = self.handle_slot_list_navigate_up();
                Task::batch([task, self.scrollbar_fade_timer(self.current_view)])
            }
            SlotListMessage::NavigateDown => {
                let task = self.handle_slot_list_navigate_down();
                Task::batch([task, self.scrollbar_fade_timer(self.current_view)])
            }
            SlotListMessage::SetOffset(offset) => {
                let task = self.handle_slot_list_set_offset(offset);
                Task::batch([task, self.scrollbar_fade_timer(self.current_view)])
            }
            SlotListMessage::ActivateCenter => self.handle_slot_list_activate_center(false),
            SlotListMessage::ActivateCenterShuffled => self.handle_slot_list_activate_center(true),
            SlotListMessage::ToggleSortOrder => self.handle_toggle_sort_order(),
            SlotListMessage::ScrollbarFadeComplete(view, gen_id) => {
                self.handle_scrollbar_fade_complete(view, gen_id)
            }
            SlotListMessage::SeekSettled(view, gen_id) => self.handle_seek_settled(view, gen_id),
            SlotListMessage::ListRests(view, gen_id) => {
                self.list_rests(view, gen_id);
                Task::none()
            }
        }
    }

    /// A list key while `modal` is on top. The pickers and Trawl steer their
    /// own lists with it; the other modals have no list, so the key stops
    /// there instead of driving the view behind them.
    fn handle_modal_list_key(&mut self, modal: ActiveModal, msg: SlotListMessage) -> Task<Message> {
        match modal {
            // Arrow keys / Tab / Enter steer the picker, not the view. Inside
            // the picker Ctrl+Enter has no shuffle meaning, so it confirms like
            // plain Enter rather than being swallowed.
            ActiveModal::DefaultPlaylistPicker => {
                use crate::widgets::default_playlist_picker::DefaultPlaylistPickerMessage;
                match msg {
                    SlotListMessage::NavigateUp => self
                        .handle_default_playlist_picker(DefaultPlaylistPickerMessage::SlotListUp),
                    SlotListMessage::NavigateDown => self
                        .handle_default_playlist_picker(DefaultPlaylistPickerMessage::SlotListDown),
                    SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled => {
                        self.handle_default_playlist_picker(
                            DefaultPlaylistPickerMessage::ActivateCenter,
                        )
                    }
                    _ => Task::none(),
                }
            }
            // The keys step the list, Enter chooses the centered account.
            // Ctrl+Enter has no shuffle meaning here.
            ActiveModal::AccountPicker => {
                use crate::widgets::account_picker::AccountPickerMessage;
                match msg {
                    SlotListMessage::NavigateUp => {
                        self.handle_account_picker(AccountPickerMessage::SlotListUp)
                    }
                    SlotListMessage::NavigateDown => {
                        self.handle_account_picker(AccountPickerMessage::SlotListDown)
                    }
                    SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled => {
                        self.handle_account_picker(AccountPickerMessage::ActivateCenter)
                    }
                    _ => Task::none(),
                }
            }
            // The keys step the list, Enter acts on the centered artist.
            ActiveModal::SimilarArtists => {
                use crate::widgets::similar_artists_modal::SimilarArtistsModalMessage;
                match msg {
                    SlotListMessage::NavigateUp => {
                        self.handle_similar_artists_modal(SimilarArtistsModalMessage::SlotListUp)
                    }
                    SlotListMessage::NavigateDown => {
                        self.handle_similar_artists_modal(SimilarArtistsModalMessage::SlotListDown)
                    }
                    SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled => {
                        self.handle_similar_artists_modal(
                            SimilarArtistsModalMessage::ActivateCenter,
                        )
                    }
                    _ => Task::none(),
                }
            }
            // The keys step (and so preview) the list, Enter chooses.
            // Ctrl+Enter has no shuffle meaning here.
            ActiveModal::MilkdropPicker => {
                use crate::widgets::milkdrop_picker::MilkdropPickerMessage;
                match msg {
                    SlotListMessage::NavigateUp => {
                        self.handle_milkdrop_picker(MilkdropPickerMessage::SlotListUp)
                    }
                    SlotListMessage::NavigateDown => {
                        self.handle_milkdrop_picker(MilkdropPickerMessage::SlotListDown)
                    }
                    SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled => {
                        self.handle_milkdrop_picker(MilkdropPickerMessage::ActivateCenter)
                    }
                    _ => Task::none(),
                }
            }
            // The keys turn the plates, Enter goes on or saves the picture.
            ActiveModal::Recap => match msg {
                SlotListMessage::NavigateUp => {
                    self.handle_recap(crate::views::RecapMessage::Step { forward: false })
                }
                SlotListMessage::NavigateDown => {
                    self.handle_recap(crate::views::RecapMessage::Step { forward: true })
                }
                SlotListMessage::ActivateCenter | SlotListMessage::ActivateCenterShuffled => {
                    self.activate_recap_plate()
                }
                _ => Task::none(),
            },
            // Enter toggles the centered seed; Ctrl+Enter plays the mix, the
            // one playable thing in here.
            ActiveModal::Trawl => {
                use crate::widgets::trawl_modal::TrawlModalMessage;
                match msg {
                    SlotListMessage::NavigateUp => {
                        // Deliberately no unfocus: Backspace (default
                        // SlotListUp) must keep deleting text in the search
                        // field — the same asymmetry as
                        // handle_slot_list_navigate_down below.
                        self.handle_trawl_modal(TrawlModalMessage::SlotListUp)
                    }
                    SlotListMessage::NavigateDown => {
                        // Tab doubles as "exit search", mirroring the regular
                        // views: drop focus so bare-key hotkeys stop landing
                        // in the input, and navigate in the same keypress.
                        let unfocus = if let Some(state) = self.trawl.modal.as_mut()
                            && state.search_input_focused
                        {
                            state.search_input_focused = false;
                            super::components::unfocus_all()
                        } else {
                            Task::none()
                        };
                        let nav = self.handle_trawl_modal(TrawlModalMessage::SlotListDown);
                        Task::batch([unfocus, nav])
                    }
                    SlotListMessage::ActivateCenter => {
                        self.handle_trawl_modal(TrawlModalMessage::ActivateCenter)
                    }
                    SlotListMessage::ActivateCenterShuffled => {
                        self.handle_trawl_modal(TrawlModalMessage::PlayMix)
                    }
                    _ => Task::none(),
                }
            }
            ActiveModal::TextInputDialog
            | ActiveModal::Eq
            | ActiveModal::About
            | ActiveModal::Info => Task::none(),
        }
    }

    /// Fire a delayed task that will clear the scrollbar after the fade period.
    /// Carries the scroll generation it was fired at: a timer from an earlier
    /// scroll no longer matches and does nothing.
    pub(crate) fn scrollbar_fade_timer(&self, view: View) -> Task<Message> {
        let gen_id = self
            .view_page(view)
            .map_or(0, |p| p.common().slot_list.scroll_generation_id);

        Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                gen_id
            },
            move |id| Message::SlotList(SlotListMessage::ScrollbarFadeComplete(view, id)),
        )
    }

    /// Fire a short debounced task to trigger artwork prefetch after scrollbar
    /// seek settles. Uses the same generation-ID guard — only the last seek's
    /// timer passes the check.
    pub(crate) fn seek_settled_timer(&self, view: View) -> Task<Message> {
        let gen_id = self
            .view_page(view)
            .map_or(0, |p| p.common().slot_list.scroll_generation_id);
        seek_settled_after(gen_id, move |id| SlotListMessage::SeekSettled(view, id))
    }

    fn handle_scrollbar_fade_complete(&mut self, view: View, gen_id: u64) -> Task<Message> {
        if let Some(page) = self.view_page_mut(view) {
            let sl = &mut page.common_mut().slot_list;
            if sl.scroll_generation_id == gen_id {
                sl.last_scrolled = None;
            }
        }
        Task::none()
    }

    /// When the scrollbar seek settles (150ms idle), trigger artwork prefetch
    /// for the target viewport. This runs the same artwork-loading logic that
    /// the normal navigation path uses, but only once instead of per-event.
    fn handle_seek_settled(&mut self, view: View, gen_id: u64) -> Task<Message> {
        // Generation-ID guard: only the most recent seek's timer fires
        let current_gen = self
            .view_page(view)
            .map_or(0, |p| p.common().slot_list.scroll_generation_id);
        if current_gen != gen_id {
            return Task::none();
        }

        // Dispatch to the target view's artwork-loading path.
        // For queue: dedicated zero-clone helper.
        // For library views: dispatch a synthetic SetOffset(current_offset) via
        // the trait method, which flows through the normal handler and triggers
        // artwork prefetch via the LoadLargeArtwork / prefetch_album_artwork_tasks path.
        // Settings has no artwork; the playlist editor routes slot events
        // through `EditorMessage::SlotList` and never arms a seek timer —
        // both no-op.
        match view {
            View::Queue => {
                self.queue_page.common.slot_list.seek_settled();
                self.load_queue_viewport_artwork()
            }
            View::Settings | View::PlaylistEditor => Task::none(),
            View::Harbour => {
                // Same crisp single-cover + 300px collage warm the keyboard /
                // scroll center path uses — see `warm_harbour_center_art`.
                let (rows, center) = self.harbour_centered_rows();
                self.warm_harbour_center_art(center.and_then(|i| rows.get(i)))
            }
            View::Albums
            | View::Artists
            | View::Songs
            | View::Genres
            | View::Playlists
            | View::Radios
            | View::History
            | View::Stats => {
                // The synthesized SetOffset is a click, for the centred row's
                // artwork and the next page. A scrollbar drag selects nothing,
                // so rows ticked before it stay ticked, as through a keyboard
                // scroll.
                let (msg, ticked) = self.view_page(view).map_or((None, None), |page| {
                    let offset = page.common().slot_list.viewport_offset;
                    (
                        page.synth_set_offset_message(offset),
                        page.common().ticked_rows(),
                    )
                });
                let task = msg.map_or_else(Task::none, |m| self.update(m));
                if let (Some(ticked), Some(page)) = (ticked, self.view_page_mut(view)) {
                    page.common_mut().restore_ticked_rows(ticked);
                }
                task
            }
        }
    }

    /// A step key for the list the keyboard steers: the focused browser tab's
    /// (Similar's too), else the view's. The playlist editor has no page and
    /// its slots never took these keys, since the wheel moves their cursor; it
    /// leaves a list's where it is, so there the keys do, unless a name is
    /// being typed: Tab and the arrows come out of a text field, and only the
    /// widgets know which has the caret.
    fn step_steered_list(&self, down: bool) -> Task<Message> {
        if self.current_target_view() == Some(View::PlaylistEditor) {
            let list = EditorTarget::common(self).and_then(|common| common.slot_list.list());
            return list.map_or_else(Task::none, |_| {
                crate::widgets::focused_widget_id()
                    .map(move |field| Message::Editor(EditorMessage::StepKey { down, field }))
            });
        }
        let step = if down {
            crate::widgets::SlotListPageMessage::NavigateDown
        } else {
            crate::widgets::SlotListPageMessage::NavigateUp
        };
        self.current_view_page()
            .map_or_else(Task::none, |p| Task::done(p.slot_list_message(step)))
    }

    fn handle_slot_list_navigate_up(&self) -> Task<Message> {
        debug!(
            " [SLOT_LIST] SlotListNavigateUp triggered on {:?}",
            self.current_target_view()
        );
        // Play tab navigation sound
        self.sfx_engine.play(audio::SfxType::Tab);
        // Settings is never a browser tab, so a Settings early-return is only
        // reachable when it is the foreground (non-pane) view.
        if self.current_target_view() == Some(View::Settings) {
            return Task::done(Message::Settings(views::SettingsMessage::SlotListUp));
        }
        self.step_steered_list(false)
    }

    pub(crate) fn handle_slot_list_navigate_down(&mut self) -> Task<Message> {
        // If search is focused, unfocus it as a side-effect of navigating.
        // SlotListDown (default: Tab) doubles as "exit search" — similar to Escape,
        // but also navigates the slot list in the same keypress.
        // We intentionally don't do this for SlotListUp (default: Backspace) because
        // Backspace is needed for deleting text in the search field.
        let target_view = self.current_target_view();
        let unfocus_task = if target_view == Some(View::Settings) {
            if self.settings_page.search_active {
                self.settings_page.search_active = false;
                // Keep search_query and slot_list intact so the filtered results
                // remain visible and navigable (Tab moves into search results,
                // Escape fully clears search).
            }
            super::components::unfocus_all()
        } else if let Some(page) = self.current_view_page_mut()
            && page.common().search_input_focused
        {
            page.common_mut().search_input_focused = false;
            super::components::unfocus_all()
        } else {
            Task::none()
        };

        debug!(
            " [SLOT_LIST] SlotListNavigateDown triggered on {:?}",
            target_view
        );
        // Play tab navigation sound
        self.sfx_engine.play(audio::SfxType::Tab);
        let nav_task = if target_view == Some(View::Settings) {
            Task::done(Message::Settings(views::SettingsMessage::SlotListDown))
        } else {
            self.step_steered_list(true)
        };
        Task::batch([unfocus_task, nav_task])
    }

    fn handle_slot_list_set_offset(&self, offset: usize) -> Task<Message> {
        if self.current_target_view() == Some(View::Settings) {
            return Task::done(Message::Settings(
                views::SettingsMessage::SlotListSetOffset(
                    offset,
                    iced::keyboard::Modifiers::default(),
                ),
            ));
        }
        self.current_view_page().map_or_else(Task::none, |p| {
            Task::done(
                p.slot_list_message(crate::widgets::SlotListPageMessage::SetOffset(
                    offset,
                    iced::keyboard::Modifiers::default(),
                )),
            )
        })
    }

    fn handle_slot_list_activate_center(&self, shuffled: bool) -> Task<Message> {
        let target_view = self.current_target_view();
        // Play enter/activate sound (settings handles its own SFX)
        if target_view != Some(View::Settings) {
            // Harbour is special: activating a centered *section header* toggles
            // its collapse (an expand/collapse action, not an item activation), so
            // it plays the expand SFX; a centered item activates (enter). Every
            // other view activates an item, so empty → escape, else → enter.
            let sfx = if target_view == Some(View::Harbour) {
                let (rows, center) = self.harbour_centered_rows();
                match center.and_then(|i| rows.get(i)) {
                    Some(crate::views::harbour::HarbourRow::Section { .. }) => {
                        audio::SfxType::ExpandCollapse
                    }
                    // The Trawl row always activates something (the modal).
                    Some(
                        crate::views::harbour::HarbourRow::Item { .. }
                        | crate::views::harbour::HarbourRow::Trawl { .. },
                    ) => audio::SfxType::Enter,
                    // A RandomPlay row only activates when its draw landed: with
                    // no pick the handler just toasts, so it takes the same
                    // "activates nothing" escape cue as a Hint row. `play_random_kind`
                    // gates on this same predicate, so cue and outcome cannot disagree.
                    Some(crate::views::harbour::HarbourRow::RandomPlay { kind }) => {
                        let kind = *kind;
                        if crate::views::harbour::has_random_pick(&self.harbour, kind) {
                            audio::SfxType::Enter
                        } else {
                            audio::SfxType::Escape
                        }
                    }
                    // Same rule for a one-press shelf: an empty one only toasts.
                    Some(crate::views::harbour::HarbourRow::ShelfPlay { id, .. }) => {
                        if crate::views::harbour::has_shelf_pick(&self.harbour, *id) {
                            audio::SfxType::Enter
                        } else {
                            audio::SfxType::Escape
                        }
                    }
                    // The Instant Mix row activates only with something to
                    // mix from and no build running; otherwise the press
                    // toasts or does nothing. Its handlers gate on this same
                    // predicate.
                    Some(crate::views::harbour::HarbourRow::InstantMix { from, .. }) => {
                        if crate::views::harbour::instant_mix_runs(&self.harbour, from) {
                            audio::SfxType::Enter
                        } else {
                            audio::SfxType::Escape
                        }
                    }
                    // A Hint row (keep-typing / searching / no matches)
                    // activates nothing — same escape cue as an empty list.
                    Some(crate::views::harbour::HarbourRow::Hint(_)) | None => {
                        audio::SfxType::Escape
                    }
                }
            } else if self.focused_list_is_empty(target_view) {
                audio::SfxType::Escape
            } else {
                audio::SfxType::Enter
            };
            self.sfx_engine.play(sfx);
        }
        if target_view == Some(View::Settings) {
            return Task::done(Message::Settings(views::SettingsMessage::EditActivate));
        }
        let activate = crate::widgets::SlotListPageMessage::ActivateCenter(shuffled);
        self.current_view_page()
            .map_or_else(Task::none, |p| Task::done(p.slot_list_message(activate)))
    }

    /// Whether the focused list shows no rows, by the rule its view renders
    /// with: the library views render their buffer as the server returned it
    /// (their search runs on the server), the Queue and Radios filter
    /// client-side, and the playlist editor renders its whole buffer (no
    /// search box reaches it). `None` is the Similar browser tab (no `View`
    /// variant), so the answer follows the focused list rather than the host
    /// view.
    pub(crate) fn focused_list_is_empty(&self, target_view: Option<View>) -> bool {
        match target_view {
            Some(View::Queue) => self.filter_queue_songs().is_empty(),
            Some(View::Albums) => self.library.albums.is_empty(),
            Some(View::Songs) => self.library.songs.is_empty(),
            Some(View::Artists) => self.library.artists.is_empty(),
            Some(View::Genres) => self.library.genres.is_empty(),
            Some(View::Playlists) => self.library.playlists.is_empty(),
            Some(View::Radios) => self.filter_radio_stations().is_empty(),
            Some(View::History) => self.history.rows.is_empty(),
            Some(View::Stats) => self.stats.rows.is_empty(),
            Some(View::Harbour | View::Settings) => false,
            Some(View::PlaylistEditor) => self
                .playlist_editor
                .as_ref()
                .is_none_or(|e| e.songs.is_empty()),
            None => self
                .similar_songs
                .as_ref()
                .is_none_or(|s| s.songs.is_empty()),
        }
    }
}
