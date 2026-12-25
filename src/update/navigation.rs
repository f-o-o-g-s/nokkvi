//! Navigation message handlers

use std::time::Duration;

use iced::Task;
use nokkvi_data::{audio, backend::app_service::AppService, services::auth::SessionCheck};
use tracing::{debug, error, info, warn};

use crate::{
    Nokkvi, Screen, View,
    app_message::{
        LoginFailure, LoginProgress, Message, NavigationMessage, OpenMenu, PlaybackMessage,
    },
    services,
    update::{
        AlbumSpec, AlbumsTarget, ArtistSpec, ArtistsTarget, GenreSpec, GenresTarget, SongSpec,
        SongsTarget, list_loading::PagedTarget, pending_expand_resolve::ResolveSpec,
    },
    views,
    widgets::{
        self,
        nav_bar::{NavFocus, NavHidden, NavItem, NavTabOrder, ShownItems, ShownTabs},
    },
};

// === pending-expand helpers ===

/// 2s delayed task that emits a single
/// `Message::Navigation(NavigationMessage::ExpandTimeout(..))` carrying the
/// chain's `PendingExpand`. The collapsed `handle_pending_expand_timeout`
/// verifies the variant + id still match the active target before toasting,
/// so superseded clicks stay silent. Songs only enter the find-and-expand
/// chain via the CenterOnPlaying (Shift+C) fallback.
pub(crate) fn pending_expand_timeout_task(pending: crate::state::PendingExpand) -> Task<Message> {
    Task::perform(
        async {
            tokio::time::sleep(Duration::from_secs(2)).await;
        },
        move |()| Message::Navigation(NavigationMessage::ExpandTimeout(pending)),
    )
}

/// Toast a "Finding {entity}…" notification iff `expected` still matches the
/// active pending-expand target (same variant + same id; `for_browsing_pane`
/// is ignored). Called by the collapsed `handle_pending_expand_timeout`
/// dispatcher — superseded clicks stay silent because the active target
/// has already been replaced or cleared. Discriminant equality plus
/// `match_key()` covers the "same variant + same id" contract without an
/// N×N pairing match.
fn pending_expand_timeout_toast(app: &mut Nokkvi, expected: &crate::state::PendingExpand) {
    let id_matches = app.pending_expand.target.as_ref().is_some_and(|active| {
        std::mem::discriminant(active) == std::mem::discriminant(expected)
            && active.match_key() == expected.match_key()
    });
    if id_matches {
        let label = match expected {
            crate::state::PendingExpand::Album { .. } => "Finding album…",
            crate::state::PendingExpand::Artist { .. } => "Finding artist…",
            crate::state::PendingExpand::Genre { .. } => "Finding genre…",
            crate::state::PendingExpand::Song { .. } => "Finding song…",
        };
        app.toast_info(label);
    }
}

/// Single source of truth for the find-and-expand priming reset. Called by
/// every `handle_navigate_and_expand_*`, `handle_browser_pane_navigate_and_expand_*`,
/// and `start_center_on_playing_*_chain` site after the caller decides which
/// entity is being targeted. Differences across entities are limited to the
/// page-state field the reset hits; songs additionally skip
/// `expansion.clear()` because songs aren't expandable.
///
/// Always resets `pending_expand.center_only = false`. CenterOnPlaying
/// callers re-arm the flag *after* this returns — keep that order.
///
/// Returns whether the rows stayed (`Nokkvi::keep_rows_for_find`): the search
/// then goes on from them (`Nokkvi::go_on_finding`) instead of a fresh load.
#[must_use]
pub(crate) fn prime_expand_target(app: &mut Nokkvi, pending: crate::state::PendingExpand) -> bool {
    use crate::state::PendingExpand;

    let keeps = match &pending {
        PendingExpand::Album { .. } => {
            app.keep_rows_for_find::<AlbumsTarget>(|app| app.albums_page.expansion.clear())
        }
        PendingExpand::Artist { .. } => {
            app.keep_rows_for_find::<ArtistsTarget>(|app| app.artists_page.expansion.clear())
        }
        PendingExpand::Genre { .. } => {
            app.keep_rows_for_find::<GenresTarget>(|app| app.genres_page.expansion.clear())
        }
        PendingExpand::Song { .. } => app.keep_rows_for_find::<SongsTarget>(|_| {}),
    };
    app.pending_expand.center_only = false;
    if keeps {
        app.pending_expand.target = Some(pending);
        return true;
    }
    match &pending {
        crate::state::PendingExpand::Album { .. } => {
            app.albums_page.common.search_input_focused = false;
            app.albums_page.common.active_filter = None;
            app.albums_page.common.search_query.clear();
            app.albums_page.expansion.clear();
            app.albums_page.common.slot_list.viewport_offset = 0;
            app.albums_page.common.clear_selection_for_expand_prime();
            app.library.albums.clear();
        }
        crate::state::PendingExpand::Artist { .. } => {
            app.artists_page.common.search_input_focused = false;
            app.artists_page.common.active_filter = None;
            app.artists_page.common.search_query.clear();
            app.artists_page.expansion.clear();
            app.artists_page.common.slot_list.viewport_offset = 0;
            app.artists_page.common.clear_selection_for_expand_prime();
            app.library.artists.clear();
        }
        crate::state::PendingExpand::Genre { .. } => {
            app.genres_page.common.search_input_focused = false;
            app.genres_page.common.active_filter = None;
            app.genres_page.common.search_query.clear();
            app.genres_page.expansion.clear();
            app.genres_page.common.slot_list.viewport_offset = 0;
            app.genres_page.common.clear_selection_for_expand_prime();
            app.library.genres.clear();
        }
        crate::state::PendingExpand::Song { .. } => {
            app.songs_page.common.search_input_focused = false;
            app.songs_page.common.active_filter = None;
            app.songs_page.common.search_query.clear();
            // Songs aren't expandable — no expansion field to clear.
            app.songs_page.common.slot_list.viewport_offset = 0;
            app.songs_page.common.clear_selection_for_expand_prime();
            app.library.songs.clear();
        }
    }
    app.pending_expand.target = Some(pending);
    false
}

/// What a view switch does about a view opened over the panes of a layout
/// without a main pane (`LayoutState::main_zoomed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoomRule {
    /// The user asked for the view: it opens over the panes when it has no
    /// pane of its own and the layout no main pane.
    Open,
    /// A way back from Settings or the playlist editor, or into the editor:
    /// the window shows what it showed before.
    Keep,
}

// === login tail ===

/// How a session started, which decides its API-key step and what a
/// refused session check means.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LoginKind {
    /// A password login: a fresh key now, before the session is handed over
    /// (fails the login only when the server sent no token pair and no key
    /// could be set up). The server just took the password, so a check it
    /// refuses with error 40 is its failed-login lockout, waited out.
    Password,
    /// A resume: a session still on the token pair moves to a key in the
    /// background once its queue is claimed, so startup never waits on it.
    /// A check the server refuses ends the saved session.
    Resume,
}

/// Where a resume gets its session from.
pub(crate) enum ResumeSource {
    /// The session the launch read from storage, tokens in hand.
    Stored(crate::state::StoredSession),
    /// A saved account's session, read from storage when the resume runs
    /// (`nokkvi_data::accounts::saved_session`).
    Saved(nokkvi_data::credentials::SessionOwner),
}

/// How a login in flight reports to its form: each call sends one
/// [`LoginProgress`] through the login task's progress channel.
type ProgressReport =
    dyn Fn(LoginProgress) -> futures::future::BoxFuture<'static, ()> + Send + Sync;

/// Everything after a login or resume authenticated `shell`, up to the
/// `LoginSuccess` the root takes over: the session check, the JWT-refresh
/// persistence, the API-key step, and this session's own queue.
async fn finish_login(
    shell: AppService,
    kind: LoginKind,
    report: &ProgressReport,
) -> Result<crate::app_message::LoginSuccess, LoginFailure> {
    if kind == LoginKind::Resume {
        check_resumed_session(&shell).await?;
    }

    if kind == LoginKind::Password {
        shell.establish_api_key().await?;
        // After the key step: a fresh key is never under an old
        // credential's lockout.
        check_new_session(&shell, report).await?;
    }

    // The session stands: make it the live one, with the tokens it holds
    // right now (a JWT the checks above refreshed included). Before this
    // nothing of it is on disk; another account's session still in the live
    // keys is parked, not overwritten (`accounts::activate_session`).
    let owner = nokkvi_data::credentials::SessionOwner {
        server_url: shell.auth().get_server_url().await,
        username: shell.auth().username().await,
    };
    if let Err(e) = nokkvi_data::accounts::activate_session(
        shell.storage(),
        &owner,
        &shell.auth().get_token().await,
        &shell.auth().get_subsonic_credential().await,
    ) {
        warn!(target: "nokkvi::auth", "Failed to save the session: {e:#}");
    }

    // Persist every refreshed JWT from here on, so the next launch resumes
    // with it. The write names this session's owner: an answer still on its
    // way when the user switches accounts goes to this account's parked
    // session, never into the session that replaced it.
    let storage = shell.storage().clone();
    shell
        .auth()
        .set_token_refresh_callback(std::sync::Arc::new(move |new_token: &str| {
            if let Err(e) = nokkvi_data::accounts::save_refreshed_jwt(&storage, &owner, new_token) {
                tracing::warn!("Failed to persist refreshed JWT: {e}");
            }
        }))
        .await;

    // Load this session's own queue before anything reads it: a login to
    // another server must not show the previous server's queue.
    if let Err(e) = shell.claim_queue_for_session().await {
        tracing::warn!("Could not load this session's queue: {e:#}");
    }

    if kind == LoginKind::Resume {
        // Tracked, so a logout drains it before the stored session is cleared.
        let upgrading = shell.clone();
        shell
            .task_manager()
            .spawn("api_key_upgrade", move || async move {
                upgrading.upgrade_resumed_session_to_api_key().await;
            });
    }

    // The URL the session connected to (a login resolves the typed input to
    // the candidate that answered; a resume holds the stored one with its
    // scheme lowercased), so the root persists that rather than the input.
    let resolved_url = shell.auth().get_server_url().await;
    let username = shell.auth().username().await;
    let user_id = shell.auth().user_id().await;
    // After the queue claim above, which can find this session's parked queue
    // unreadable.
    let unreadable = nokkvi_data::services::unreadable::take_notices(shell.storage());
    let settings = shell.settings().settings_manager();
    let config_notice = settings.lock().await.take_load_notice();
    Ok(crate::app_message::LoginSuccess {
        shell,
        resolved_url,
        username,
        user_id,
        unreadable,
        config_notice,
    })
}

/// A resume's first requests: the saved session is checked before the home
/// screen's first burst sends it, which tripped Navidrome's failed-login
/// lockout for the login after a password change (#14). The JWT goes first,
/// on the native API outside the Subsonic limiter: a changed password or a
/// token past its lifetime ends there at no failed login. Then one ping
/// with the saved `/rest` credential, also when the keepalive answered with
/// neither verdict (a proxy's or the server's error page), since one ping
/// costs at most one failed login. A refusal clears that account's saved
/// session. No
/// answer at all (`SessionCheck::Unreachable`: no network yet at autostart, a
/// server down) resumes as before, unchecked, without a ping that would wait
/// out a second timeout on the same dead address; so does a ping without a
/// verdict.
async fn check_resumed_session(shell: &AppService) -> Result<(), LoginFailure> {
    let verdict = match shell.auth().check_token().await {
        refused @ SessionCheck::Refused { .. } => refused,
        unreached @ SessionCheck::Unreachable(_) => unreached,
        SessionCheck::Accepted => shell.auth().check_credential().await,
        SessionCheck::Unknown(e) => {
            debug!(target: "nokkvi::auth", "The keepalive gave no verdict, asking the ping: {e:#}");
            shell.auth().check_credential().await
        }
    };
    match verdict {
        SessionCheck::Accepted => Ok(()),
        SessionCheck::Refused { .. } => {
            // Only the account being resumed: after a switch, the account
            // the user came from stays parked and one click away.
            let owner = nokkvi_data::credentials::SessionOwner {
                server_url: shell.auth().get_server_url().await,
                username: shell.auth().username().await,
            };
            if let Err(e) = nokkvi_data::accounts::end_session(shell.storage(), &owner) {
                warn!(target: "nokkvi::auth", "Failed to clear the refused session: {e}");
            }
            Err(LoginFailure::SessionEnded)
        }
        SessionCheck::Unknown(e) | SessionCheck::Unreachable(e) => {
            warn!(target: "nokkvi::auth", "Resuming without a session check: {e:#}");
            Ok(())
        }
    }
}

/// A password login's check before the home screen's first burst. The
/// server just took the password, so an error 40 here is its failed-login
/// lockout (a dead session's last requests can trip it): the form says so
/// and the login waits it out, where it used to land on a home screen whose
/// every request was refused and drop straight back to the login screen.
async fn check_new_session(
    shell: &AppService,
    report: &ProgressReport,
) -> Result<(), LoginFailure> {
    let mut verdict = shell.auth().check_credential().await;
    if verdict.lockout_possible() {
        info!(target: "nokkvi::auth", "The server turns the new session away: waiting out its failed-login lockout");
        report(LoginProgress::WaitingOutLockout).await;
        verdict =
            nokkvi_data::services::auth::wait_out_lockout(|| shell.auth().check_credential()).await;
    }
    match verdict {
        SessionCheck::Accepted => Ok(()),
        SessionCheck::Refused {
            lockout_possible: true,
        } => Err(LoginFailure::Failed(
            "Navidrome is still pausing sign-ins for this account after failed attempts. \
             If another app or device still uses the old password, update it there, then \
             try again in a minute."
                .to_owned(),
        )),
        SessionCheck::Refused {
            lockout_possible: false,
        } => Err(LoginFailure::Failed(
            "The server took the password but refuses the session's requests.".to_owned(),
        )),
        SessionCheck::Unknown(e) | SessionCheck::Unreachable(e) => {
            warn!(target: "nokkvi::auth", "Signing in without a session check: {e:#}");
            Ok(())
        }
    }
}

impl Nokkvi {
    /// The nav tabs' order as shown, read from `settings.nav_tab_order`.
    pub(crate) fn nav_tab_order(&self) -> NavTabOrder {
        NavTabOrder::from_keys(&self.settings.nav_tab_order)
    }

    /// The nav items the user hid, read from `settings.nav_hidden_items`.
    pub(crate) fn nav_hidden(&self) -> NavHidden {
        NavHidden::from_keys(&self.settings.nav_hidden_items)
    }

    /// The tabs that show, in the user's order: what the number keys count.
    pub(crate) fn shown_tabs(&self) -> ShownTabs {
        self.nav_tab_order().shown(&self.nav_hidden())
    }

    /// The items the navigation draws and the keyboard highlight walks (Focus
    /// Navigation), in order: the shown tabs with Harbour at its place among
    /// them while it shows.
    pub(crate) fn nav_items(&self) -> ShownItems {
        self.nav_tab_order().items(&self.nav_hidden())
    }

    /// The tabs the number keys count, `None` while each key keeps its view
    /// ("Number Keys Follow Tab Order", off by default): the tabs on screen,
    /// so `1` is the first tab that shows.
    pub(crate) fn tab_numbers(&self) -> Option<ShownTabs> {
        self.settings
            .number_keys_follow_tab_order
            .then(|| self.shown_tabs())
    }

    /// A nav item's right-click menu entry (a tab's, Harbour's):
    /// hide it wherever the navigation is drawn and say where it comes back
    /// from (the menu has no way to show it again).
    fn handle_hide_nav_item(&mut self, item: NavItem) {
        self.set_nav_item_hidden(item, true);
        let what = match item {
            NavItem::Tab(_) => format!("{} tab", item.label()),
            NavItem::Harbour | NavItem::Libraries => item.label().to_string(),
        };
        self.toast_info(format!(
            "{what} hidden. Show it again in Settings → Interface → Navigation."
        ));
    }

    /// Move a dragged nav item (a tab, or Harbour) to index `to` among the
    /// items the navigation draws, and persist the new order.
    fn handle_move_nav_item(&mut self, item: NavFocus, to: usize) {
        let current = self.nav_tab_order();
        let order = current.moved_item(item, to, &self.nav_hidden());
        if order != current {
            debug!(" [NAV] {item:?} moved to {to}: {:?}", order.keys());
            self.save_nav_tab_order(order);
        }
    }

    /// The app menu button's "Move to Other End": flips the setting that says
    /// which end it sits at, through the Settings row's own path.
    pub(crate) fn handle_move_menu_button(&mut self) -> Task<Message> {
        self.open_menu = None;
        self.handle_settings_general(
            "general.nav_menu_at_end".to_string(),
            crate::views::settings::items::SettingValue::Bool(!self.settings.nav_menu_at_end),
        )
    }

    /// Let go of what hung from a nav item the navigation no longer draws:
    /// its open menu (the item's own on a bar or in a Navigation pane, which
    /// is how Hide closes itself; the library picker's popover) and the
    /// keyboard highlight, which has nowhere to sit. Runs wherever the
    /// hidden items change: `set_nav_item_hidden` and a settings load (a
    /// config.toml edit).
    pub(crate) fn settle_hidden_nav_items(&mut self) {
        let hidden = self.nav_hidden();
        let menu_left = match &self.open_menu {
            // An item's own menu (on a bar, in a Navigation pane) goes with
            // the item.
            Some(OpenMenu::Context { id, .. }) => {
                id.nav_item().is_some_and(|item| hidden.hides(item))
            }
            Some(OpenMenu::LibrarySelector { .. }) => hidden.hides(NavItem::Libraries),
            _ => false,
        };
        if menu_left {
            self.open_menu = None;
        }
        if self
            .nav_focus
            .is_some_and(|focus| !self.nav_items().contains(&focus))
        {
            self.nav_focus = None;
        }
    }

    /// Show or hide one nav item in both bars and persist the choice
    /// (`nav_hidden_items`): a badge of the Visible Tabs / Visible Buttons
    /// rows, or a tab's Hide Tab menu entry.
    pub(crate) fn set_nav_item_hidden(&mut self, item: NavItem, hidden: bool) {
        let current = self.nav_hidden();
        let next = current.with(item, hidden);
        if next == current {
            return;
        }
        debug!(" [NAV] {item:?} hidden: {hidden}");
        let keys = next.keys();
        self.settings.nav_hidden_items.clone_from(&keys);
        self.settle_hidden_nav_items();
        // The Visible Tabs / Visible Buttons badges show the choice, and the
        // Hotkeys rows name the tabs the number keys count.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        self.shell_spawn("persist_nav_hidden_items", move |shell| async move {
            shell.settings().set_nav_hidden_items(keys).await
        });
    }

    /// The player bar's mode buttons the user keeps in its overflow menu
    /// only, read from `settings.player_bar_menu_modes`.
    pub(crate) fn bar_menu_modes(&self) -> crate::widgets::player_bar::MenuModes {
        crate::widgets::player_bar::MenuModes::from_keys(&self.settings.player_bar_menu_modes)
    }

    /// Which modes the Now Playing card gives a key: all of them with All
    /// Mode Keys on, else what the player bar's own two settings say.
    pub(crate) fn card_mode_keys(&self) -> crate::widgets::player_bar::CardModeKeys {
        use crate::widgets::player_bar::CardModeKeys;
        if self.settings.player_bar_card_mode_keys {
            CardModeKeys::All
        } else {
            CardModeKeys::AsTheBar {
                menu: self.bar_menu_modes(),
                show_active: self.settings.player_bar_show_active_modes,
            }
        }
    }

    /// Show one mode's button in the player bar, or keep it in the bar's
    /// overflow menu only, and persist the choice
    /// (`player_bar_menu_modes`): a badge of the two Mode Buttons rows.
    pub(crate) fn set_bar_mode_shown(
        &mut self,
        mode: crate::widgets::player_bar::ModeId,
        shown: bool,
    ) {
        let current = self.bar_menu_modes();
        let next = current.with(mode, !shown);
        if next == current {
            return;
        }
        debug!(" [PLAYER BAR] {mode:?} button shown: {shown}");
        let keys = next.keys();
        self.settings.player_bar_menu_modes.clone_from(&keys);
        // The overflow menu just gained or lost a row under an open menu.
        if matches!(
            self.open_menu,
            Some(crate::app_message::OpenMenu::PlayerModes)
        ) {
            self.open_menu = None;
        }
        // The Mode Buttons badges show the choice.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        self.shell_spawn("persist_player_bar_menu_modes", move |shell| async move {
            shell.settings().set_player_bar_menu_modes(keys).await
        });
    }

    /// Whether `key` is the Escape that just dropped a dragged tab back, so it
    /// does nothing else (a captured Escape still clears a search or leaves
    /// Settings). The strip's message always lands ahead of the key's own:
    /// iced runs a batch's widget messages before its subscriptions'.
    pub(crate) fn take_tab_drag_escape(&mut self, key: &iced::keyboard::Key) -> bool {
        use iced::keyboard::{Key, key::Named};
        std::mem::take(&mut self.tab_drag_took_escape) && matches!(key, Key::Named(Named::Escape))
    }

    /// Put the nav tabs back in the built-in order (Settings > Interface).
    pub(crate) fn handle_reset_nav_tab_order(&mut self) {
        self.sfx_engine.play(audio::SfxType::Backspace);
        if self.nav_tab_order() == NavTabOrder::default() {
            self.toast_info("The tabs are already in their original order");
            return;
        }
        self.save_nav_tab_order(NavTabOrder::default());
        self.toast_success("Tabs put back in their original order");
    }

    /// Show `order` and persist it. The built-in order is saved as an empty
    /// list, which config.toml leaves out (unless verbose config is on).
    fn save_nav_tab_order(&mut self, order: NavTabOrder) {
        let keys = if order == NavTabOrder::default() {
            Vec::new()
        } else {
            order.keys()
        };
        self.settings.nav_tab_order.clone_from(&keys);
        // The Visible Tabs badges are in this order, and the Hotkeys rows name
        // the tabs the number keys open.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        self.shell_spawn("persist_nav_tab_order", move |shell| async move {
            shell.settings().set_nav_tab_order(keys).await
        });
    }

    /// Dispatch `NavigationMessage` variants to the per-variant handlers below.
    ///
    /// Cross-cutting carrier for view switches and navigate-and-filter /
    /// navigate-and-expand chains. The 10 previously-flat `Message::*`
    /// variants collapsed onto this one carrier; `for_browsing_pane: bool`
    /// (on `NavigateAndFilter` directly, and inside `PendingExpand` for the
    /// expand variants) discriminates the top-pane vs browsing-pane chain.
    pub(crate) fn handle_navigation(&mut self, msg: NavigationMessage) -> Task<Message> {
        use crate::state::PendingExpand;
        match msg {
            NavigationMessage::SwitchView(view) => self.handle_switch_view(view),
            NavigationMessage::MoveNavItem { item, to } => {
                self.handle_move_nav_item(item, to);
                Task::none()
            }
            NavigationMessage::TabDragCancelled => {
                self.tab_drag_took_escape = true;
                Task::none()
            }
            NavigationMessage::HideNavItem(item) => {
                self.handle_hide_nav_item(item);
                Task::none()
            }
            NavigationMessage::MoveMenuButton => self.handle_move_menu_button(),
            NavigationMessage::QueueAfterPlay => self.handle_queue_after_play(),
            NavigationMessage::NavigateAndFilter {
                view,
                filter,
                for_browsing_pane: false,
            } => self.handle_navigate_and_filter(view, filter),
            NavigationMessage::NavigateAndFilter {
                view,
                filter,
                for_browsing_pane: true,
            } => self.handle_browser_pane_navigate_and_filter(view, filter),
            NavigationMessage::Expand(PendingExpand::Album {
                album_id,
                for_browsing_pane: false,
            }) => self.handle_navigate_and_expand_album(album_id),
            NavigationMessage::Expand(PendingExpand::Album {
                album_id,
                for_browsing_pane: true,
            }) => self.handle_browser_pane_navigate_and_expand_album(album_id),
            NavigationMessage::Expand(PendingExpand::Artist {
                artist_id,
                for_browsing_pane: false,
            }) => self.handle_navigate_and_expand_artist(artist_id),
            NavigationMessage::Expand(PendingExpand::Artist {
                artist_id,
                for_browsing_pane: true,
            }) => self.handle_browser_pane_navigate_and_expand_artist(artist_id),
            NavigationMessage::Expand(PendingExpand::Genre {
                genre_name,
                for_browsing_pane: false,
            }) => self.handle_navigate_and_expand_genre(genre_name),
            NavigationMessage::Expand(PendingExpand::Genre {
                genre_name,
                for_browsing_pane: true,
            }) => self.handle_browser_pane_navigate_and_expand_genre(genre_name),
            // Songs aren't an Expand call site today — `Expand(Song)` is a
            // forward-compatible shape. The CenterOnPlaying flow primes Song
            // targets via `start_center_on_playing_chain` (not Expand).
            NavigationMessage::Expand(PendingExpand::Song { .. }) => Task::none(),
            NavigationMessage::ExpandTimeout(pending) => {
                self.handle_pending_expand_timeout(pending)
            }
        }
    }

    pub(crate) fn handle_session_expired(&mut self) -> Task<Message> {
        // Several requests can be rejected together (a scrolling view's page
        // loads; a star and a scrobble). The first one ends the session; the
        // rest find none and must not toast again or wipe a login form the
        // user is already typing into. A rejection from a session that has
        // ended never gets this far: `shell_task` stamps its results and the
        // root drops a stale one (`Message::SessionScoped`).
        if self.screen != Screen::Home {
            debug!(" [SESSION] Rejection ignored: no session to end");
            return Task::none();
        }
        info!(" [SESSION] Session expired (the server rejected the session)");
        // Shared session teardown — see `Nokkvi::reset_session_state` in
        // `update/components.rs`. Session-expired surfaces a user-facing
        // toast (the user didn't take this action, so they need to know
        // why they're back at the Login screen).
        let stop_task = self.reset_session_state(crate::update::components::SessionEnd::Ended);
        self.toast_info("Session expired. Please log in again.");
        stop_task
    }

    /// Mutable references to every slot-list page's shared `SlotListPageState`.
    /// The whole-app fan-outs (reveal-lock clears, window-focus propagation,
    /// search-focus clears, the resize slot-count loop in `update/window.rs`)
    /// share this one array instead of each repeating the nine page fields. It
    /// stays hand-maintained — adding a page means adding it here; the `; 9`
    /// length only forces the count to match the elements listed, it won't
    /// catch a page silently left out.
    pub(super) fn all_slot_list_commons_mut(
        &mut self,
    ) -> [&mut crate::widgets::SlotListPageState; 9] {
        [
            &mut self.albums_page.common,
            &mut self.artists_page.common,
            &mut self.genres_page.common,
            &mut self.playlists_page.common,
            &mut self.queue_page.common,
            &mut self.songs_page.common,
            &mut self.radios_page.common,
            &mut self.similar_page.common,
            &mut self.harbour_page.common,
        ]
    }

    /// Clear the auto-hide toolbar reveal-locks on every slot-list page.
    ///
    /// Called on unmount edges where a page's header leaves the widget tree with
    /// a reveal-lock still set — chiefly a main-view switch (the outgoing view's
    /// header `mouse_area` / sort `pick_list` unmount, so `on_exit` / `on_close`
    /// can't fire to clear `toolbar_hovered` / `toolbar_dropdown_open`) and
    /// session reset. Clearing every page is idempotent and drift-proof: only
    /// the rendered view reads its own flags, and a genuinely-hovered mounted
    /// header re-fires `on_enter` on the next cursor event. Search state is left
    /// intact (an active filter legitimately keeps the toolbar revealed).
    pub(crate) fn clear_all_toolbar_reveal_locks(&mut self) {
        for common in self.all_slot_list_commons_mut() {
            common.reset_reveal_locks();
        }
        // The queue toolbar's playlist identity holds a hover of its own.
        self.queue_page.collapse_playlist_strip();
    }

    /// Clear any in-progress within-list reorder drag on both the queue and the
    /// editor. Called on the same unmount / focus-loss edges as
    /// [`Self::clear_all_toolbar_reveal_locks`]: a held drag that loses its
    /// `ButtonReleased` (a hotkey main-view switch, logout, or the OS window
    /// losing focus so an unfocused Wayland surface stops delivering pointer
    /// events) would otherwise strand `drag_source`, keeping the floating ghost
    /// alive and driving edge auto-scroll when the surface re-mounts. There is no
    /// heartbeat/timeout — these clears (called on every unmount edge) are the
    /// recovery, and even before one fires the auto-scroll is bounded by the slot
    /// list's `move_up`/`move_down` end clamps, so a stranded drag cannot run
    /// away. Idempotent.
    pub(crate) fn clear_stranded_within_list_drag(&mut self) {
        self.queue_page.clear_drag();
        if let Some(editor) = self.playlist_editor.as_mut() {
            editor.clear_drag();
        }
    }

    /// Forget the row under the pointer on every page. A row says that the
    /// pointer left it (`on_exit`) only while it is drawn, so one that went
    /// away under a pointer at rest (a view key, another browsing tab, a pane
    /// closing) stayed hovered, and the next press or drop anywhere took it:
    /// a drag in the playlist editor added a song pointed at in Songs before.
    /// Runs in the settle after any message that changed which lists are drawn
    /// or where (`take_screen_change`). A row that stays under the pointer
    /// says so again at its next move.
    pub(crate) fn forget_hovered_rows(&mut self) {
        for common in self.all_slot_list_commons_mut() {
            common.slot_list.hovered_slot = None;
        }
        if let Some(editor) = self.playlist_editor.as_mut() {
            editor.common.slot_list.hovered_slot = None;
        }
    }

    /// Mark every slot-list page as OS-window-focused or not. The auto-hide
    /// toolbar's transient reveals (hover / open dropdown / hotkey timer /
    /// focused-but-empty search) are gated on this in `toolbar_revealed`, so
    /// losing focus collapses a mid-reveal toolbar even if its `on_exit` never
    /// fired (unfocused Wayland surfaces stop delivering pointer events) and even
    /// if the cursor is parked in the hover zone. A non-empty search filter is
    /// not gated.
    pub(crate) fn set_all_window_focused(&mut self, focused: bool) {
        for common in self.all_slot_list_commons_mut() {
            common.set_window_focused(focused);
        }
    }

    /// Drop search-input focus only on pages whose search box actually UNMOUNTS
    /// on focus loss — i.e. when the auto-hide toolbar collapses (auto-hide on
    /// and no active filter). There iced silently drops the text_input focus but
    /// never fires our blur, so a lingering `search_input_focused` would re-reveal
    /// the header on refocus with the cursor nowhere near it. When the box stays
    /// mounted (an active filter, or auto-hide off) it keeps real iced focus, so
    /// clearing the flag would desync it and break Tab-out / Escape, which both
    /// read this flag — leave it. The search *query* is always left intact.
    pub(crate) fn clear_all_search_input_focus(&mut self) {
        if !crate::theme::is_autohide_toolbar() {
            return;
        }
        for common in self.all_slot_list_commons_mut() {
            if common.search_query.is_empty() {
                common.search_input_focused = false;
            }
        }
    }

    /// Cancel an in-progress roulette spin, restoring the original viewport
    /// before clearing state so the user lands back where they started rather
    /// than mid-spin. No-op without a spin. Used on the unmount edges that
    /// take the spinning list off screen (a view switch, entering theater).
    pub(crate) fn cancel_roulette_restoring_offset(&mut self) {
        let Some(state) = self.roulette.as_ref() else {
            return;
        };
        let prev = state.view;
        let original = state.original_offset;
        let total = state.total_items;
        self.roulette = None;
        self.roulette_apply_offset(prev, original, total);
        self.sfx_engine.play(audio::SfxType::Escape);
    }

    pub(crate) fn handle_switch_view(&mut self, view: View) -> Task<Message> {
        // The gear button, a strip click and every other mouse route that
        // switches the view must never do it invisibly behind Theater Mode.
        let exit_theater = self.exit_theater();
        // A layout without a main pane opens a view that has no pane over
        // the panes; its tab (or key) pressed again gives them back.
        if self.main_view_zoomed() && view == self.current_view {
            return Task::batch([exit_theater, self.unzoom_main_view()]);
        }
        Task::batch([exit_theater, self.switch_view_inner(view, ZoomRule::Open)])
    }

    /// Go back to `view` from a surface that covered everything (Settings,
    /// the playlist editor): what the window showed before comes back as it
    /// was, a view opened over the panes still over them and the panes of a
    /// layout without a main pane still the panes.
    pub(crate) fn return_to_view(&mut self, view: View) -> Task<Message> {
        let exit_theater = self.exit_theater();
        Task::batch([exit_theater, self.switch_view_inner(view, ZoomRule::Keep)])
    }

    /// Show the playlist editor for the session just installed in
    /// `playlist_editor` (the guard in `switch_view_inner` needs it set
    /// first). Remembers where the edit was launched from so discard/exit
    /// returns there (mirrors `pre_settings_view`), then switches through
    /// `switch_view_inner`, so the outgoing view gets the teardown of any
    /// view switch: the open menu, its reveal locks, a stranded drag, and a
    /// roulette spin or find-and-expand chain running on it.
    pub(crate) fn enter_editor_view(&mut self) -> Task<Message> {
        // Re-entry from the editor itself would trap the return view on the
        // editor.
        self.editor_return_view = if self.current_view == View::PlaylistEditor {
            View::Playlists
        } else {
            self.current_view
        };
        self.switch_view_inner(View::PlaylistEditor, ZoomRule::Keep)
    }

    fn switch_view_inner(&mut self, view: View, zoom: ZoomRule) -> Task<Message> {
        // What the switch brings on screen besides `view` loads too, in the
        // settle after this message: leaving Settings uncovers every pane of
        // the layout at once.
        let was_zoomed = self.split_zoomed();
        // Close any open overlay menu — its anchor (cursor position, trigger
        // bounds) is tied to the previous view's layout.
        self.open_menu = None;
        // A tab click or number key leaves no keyboard highlight behind.
        self.nav_focus = None;

        // The outgoing view's header mouse_area / sort pick_list unmount on the
        // switch, so their on_exit / on_close can't fire to clear a set
        // reveal-lock — a keyboard-driven switch would otherwise leave the
        // toolbar stuck revealed on return. Mirrors clear_browsing_panel_reveal_locks.
        self.clear_all_toolbar_reveal_locks();

        // A keyboard-driven main-view switch mid-drag unmounts the queue/editor
        // DragColumn before its ButtonReleased fires, so clear any stranded
        // within-list drag (floating ghost + edge auto-scroll) on the same edge.
        self.clear_stranded_within_list_drag();

        // Save current view before entering Settings so we can restore it on close
        if view == View::Settings && self.current_view != View::Settings {
            self.pre_settings_view = self.current_view;
        }
        // A switch out of Settings goes where it was sent; closing Settings
        // (its toggle, its nav tab, Escape at its top level) goes through
        // `handle_close_settings`, which sends it back to `pre_settings_view`.
        // The playlist editor is reachable only while a session is active
        // (via the contextual "Editing" pill). Guard against routing here
        // without one — fall back to the queue rather than rendering an
        // empty editor split.
        let view = if view == View::PlaylistEditor && self.playlist_editor.is_none() {
            View::Queue
        } else {
            view
        };
        // Play view select SFX for tab/hotkey switching
        self.sfx_engine.play(audio::SfxType::ViewSelect);
        self.current_view = view;
        // A view kept as a tab of a pane comes up in that pane.
        self.reveal_view_tab(view);
        // In a layout without a main pane a view with no pane of its own
        // takes the largest view pane, which becomes the main pane
        // (`adopt_main_pane`), and opens over the panes only where no pane
        // can take that role; a view with a pane only takes the keyboard.
        // Settings and the playlist editor cover everything and leave the
        // flag for the way back.
        let mut adopted = false;
        if zoom == ZoomRule::Open && crate::state::pane_view_of(view).is_some() {
            let homeless = !self.layout.has_main() && !self.layout.is_pinned(view);
            adopted = homeless && self.adopt_main_pane();
            self.layout.main_zoomed = homeless && !adopted;
        }
        self.close_zoomed_split(was_zoomed);
        if adopted {
            // The panes changed: settled and saved as an edit is, and the
            // settle loads the view the main pane now shows.
            let changed = self.pane_layout_changed();
            let ring = self.show_focus_ring();
            return Task::batch([changed, ring]);
        }
        // With panes up, a view that is not pinned opens in the main pane; a
        // pinned one only took the keyboard. Either way the browsing panel's
        // tab must not show a view that is now on screen elsewhere.
        self.sync_main_view();
        let reconcile = self.reconcile_browsing_tab();
        // A nav tab's click can move the keyboard to another pane.
        let ring = self.show_focus_ring();
        // The view is entered here even when it was on screen already (the
        // queue reloads, Harbour re-rolls), and put on record so the settle
        // does not enter it again.
        self.layout.note_entered(view);
        Task::batch([reconcile, ring, self.view_entered_task(view)])
    }

    /// Stop the work that follows a list which is no longer on screen: a
    /// roulette spin (continuing it would scroll rows nobody sees and play
    /// one of them on the next Enter), a find-and-expand chain, and the
    /// top-pin a chain leaves behind. Runs in the settle after any message
    /// that took a view off screen (`settle_pane_layout`), by whatever route:
    /// a view switch, a pane-layout change, the window shrinking under the
    /// panes. One that runs in a pane which stays on screen keeps going.
    ///
    /// `PendingExpand::host_view()` names where a chain shows its result:
    /// top-pane chains host on Albums / Artists / Genres / Songs,
    /// browsing-pane chains on Queue (the panel shows only beside it).
    pub(crate) fn stop_work_on_hidden_lists(&mut self) {
        if self
            .roulette
            .as_ref()
            .is_some_and(|state| !self.view_on_screen(state.view))
        {
            self.cancel_roulette_restoring_offset();
        }
        if let Some(host_view) = self.pending_expand.target.as_ref().map(|p| p.host_view())
            && !self.view_on_screen(host_view)
        {
            self.cancel_pending_expand();
        }
        // The top-pin can outlive the target by the brief window between
        // try_resolve_* consuming the target and TracksLoaded/AlbumsLoaded
        // re-pinning. Drop it on the same condition.
        if let Some(pin) = self.pending_expand.top_pin.as_ref() {
            let host_view = match pin {
                crate::state::PendingTopPin::Album(_) => View::Albums,
                crate::state::PendingTopPin::Artist(_) => View::Artists,
                crate::state::PendingTopPin::Genre(_) => View::Genres,
            };
            let in_browsing_pane =
                self.browsing_panel.is_some() && self.view_on_screen(View::Queue);
            if !self.view_on_screen(host_view) && !in_browsing_pane {
                self.pending_expand.top_pin = None;
            }
        }
    }

    /// What a view loads as it comes on screen: its first page when it has
    /// none, a fresh Harbour, the queue, and the artwork of the rows it shows.
    /// A view switch runs it for the view switched to, and a pane-layout
    /// change for every view the change put on screen.
    pub(crate) fn view_entered_task(&mut self, view: View) -> Task<Message> {
        match view {
            View::Albums if self.library.albums.is_empty() => Task::done(Message::LoadAlbums),
            View::Artists if self.library.artists.is_empty() => Task::done(Message::LoadArtists),
            View::Songs if self.library.songs.is_empty() => Task::done(Message::LoadSongs),
            View::Genres if self.library.genres.is_empty() => Task::done(Message::LoadGenres),
            View::Playlists if self.library.playlists.is_empty() => {
                Task::done(Message::LoadPlaylists)
            }
            View::Radios if self.library.radio_stations.is_empty() => {
                Task::done(Message::LoadRadioStations)
            }
            // Harbour's artwork warm-up is loader-driven, not slot-list-viewport
            // driven, so it doesn't join the `prefetch_view_artwork` group
            // below — it re-warms explicitly on every entry instead (the LRUs
            // may have evicted its covers while the user browsed other views;
            // every warm is cache/pending/failed-gated, so a warm cache re-runs
            // free).
            View::Harbour => {
                let mut tasks = Vec::new();
                // Refresh the shelves on EVERY entry, not just the first:
                // Recently Played / Most Played go stale the moment something
                // plays, and the random shelves re-roll fresh picks. The
                // generation + atomic-replace machinery keeps the current
                // shelves rendered until the new data lands, so there is no
                // flicker and no need for a header refresh button. Skip only
                // when a load is already in flight.
                if !self.harbour.shelves_loading {
                    // Called synchronously (no message hop) so the loading
                    // flag is set before this frame ends — the in-flight
                    // guard above is exact, not one-frame-late.
                    let load = self.handle_load_harbour();
                    tasks.push(load);
                }
                // A library-scope change made from ANOTHER view dropped the old
                // search results (`invalidate_shelves`) but kept the query —
                // re-fire it here so re-entry shows new-scope results instead
                // of the previous scope's (or a stuck hint).
                if !self.harbour.search_query.trim().is_empty()
                    && self.harbour.search_results.is_none()
                    && !self.harbour.search_loading
                {
                    let query = self.harbour.search_query.clone();
                    tasks.push(self.handle_harbour_search(query));
                }
                let generation = self.harbour.shelves_generation.current();
                tasks.push(self.warm_harbour_artwork(generation));
                tasks.push(self.warm_harbour_current_center());
                Task::batch(tasks)
            }
            // Always reload queue to reflect changes; also kick a lyrics
            // resolve for the current track if it played while the Queue view
            // (the only lyrics surface) was hidden — the song-change hook
            // deliberately skips network work off-surface.
            View::Queue => Task::batch([
                Task::done(Message::LoadQueue),
                self.lyrics_kick_if_unresolved(),
            ]),
            View::Settings => {
                // Entries are rebuilt in update (not per frame), so entering
                // the view must populate the cache: first entry, re-entry
                // after Escape cleared it, or a dirty mark set while away
                // (current_view is already View::Settings here, so the
                // refresh gate passes).
                self.refresh_settings_entries_if_dirty();
                // The server's player row may have changed since login (the
                // web UI's Players settings): read it again, once per open.
                self.fetch_player_override_task()
            }
            // Data already loaded (the editor's buffer by its enter flow) —
            // re-prefetch artwork for the current slot_count in case the
            // window was resized, or Track Artwork changed, while away.
            View::PlaylistEditor
            | View::Albums
            | View::Artists
            | View::Songs
            | View::Genres
            | View::Playlists
            | View::Radios => self.prefetch_view_artwork(view),
        }
    }

    /// A play replaced the queue ([`NavigationMessage::QueueAfterPlay`]).
    /// The Queue view takes the screen as it always did, except where the
    /// pane layout already shows it beside the view the play came from: then
    /// nothing moves, and the queue only reloads.
    pub(crate) fn handle_queue_after_play(&mut self) -> Task<Message> {
        // A queue kept behind another tab of its pane stays there too: the
        // tab that is up was the user's pick, and a play is no reason to
        // flip it.
        if self.layout_active()
            && (self.view_on_screen(View::Queue) || self.layout.is_pinned(View::Queue))
            && self.current_view != View::Queue
        {
            return Task::done(Message::LoadQueue);
        }
        self.handle_switch_view(View::Queue)
    }

    /// Close Settings and return to the view that was active before Settings was opened.
    pub(crate) fn handle_close_settings(&mut self) -> Task<Message> {
        let target = self.pre_settings_view;
        self.return_to_view(target)
    }

    pub(crate) fn handle_login(&mut self, login_msg: views::LoginMessage) -> Task<Message> {
        let (task, action) = self.login_page.update(login_msg);

        // Handle the returned Task from LoginPage
        let mapped_task = task.map(Message::Login);

        // Handle the returned Action
        match action {
            views::LoginAction::None => mapped_task,
            // Handed to the core in this update, so the switch's prefill (or
            // its busy form) lands before the next frame draws the list.
            views::LoginAction::SwitchAccount(owner) => Task::batch([
                mapped_task,
                self.handle_accounts(crate::app_message::AccountsMessage::Switch(owner)),
            ]),
            views::LoginAction::RemoveAccount(owner) => Task::batch([
                mapped_task,
                self.handle_accounts(crate::app_message::AccountsMessage::Remove(owner)),
            ]),
            views::LoginAction::Shown => {
                self.accounts.refresh_clock();
                mapped_task
            }
            views::LoginAction::AttemptLogin {
                server_url,
                username,
                password,
            } => {
                // Share the cached storage from a previous logout (if any).
                // Cloned, not taken: a failed attempt drops its shell, and the
                // retry must not open a second handle on a database that a
                // background task (a logout's key revoke) still holds open.
                // Two shells never use it at once: `login_in_progress` lets
                // one attempt (or the resume) run at a time.
                let cached = self.cached_storage.clone();
                // A logout or Add account… leaves the form free at once, while
                // the session before may still be stopping: this one starts
                // after it has.
                let teardown = self.accounts.teardown_finished();
                // Chain the login task with the mapped task
                Task::batch([
                    mapped_task,
                    Task::sip(
                        iced::task::sipper(async move |progress| {
                            let report = move |p| -> futures::future::BoxFuture<'static, ()> {
                                let mut progress = progress.clone();
                                Box::pin(async move { progress.send(p).await })
                            };
                            teardown.await;
                            let shell = match cached {
                                Some(storage) => AppService::new_with_storage(storage).await,
                                None => AppService::new().await,
                            }?;
                            shell.auth().login(server_url, username, password).await?;
                            finish_login(shell, LoginKind::Password, &report).await
                        }),
                        Message::LoginProgress,
                        |r| Message::LoginResult(Box::new(r)),
                    ),
                ])
            }
        }
    }

    /// Resume session from stored JWT + subsonic credential (no password needed).
    ///
    /// Creates an AppService and uses resume_session() instead of login().
    /// If the JWT is expired, the first API call will fail with 401.
    pub(crate) fn handle_resume_session(&mut self) -> Task<Message> {
        let Some(session) = self.stored_session.take() else {
            warn!("Resume session called but no stored session found");
            return Task::none();
        };
        self.start_resume(ResumeSource::Stored(session))
    }

    /// Start a resume: the launch's stored session, or a saved account's
    /// (a switch). Both run the same session check, key upgrade and queue
    /// claim (`finish_login`), so a switch is as safe against the server's
    /// failed-login lockout as a launch.
    pub(crate) fn start_resume(&mut self, source: ResumeSource) -> Task<Message> {
        match &source {
            ResumeSource::Stored(session) => {
                info!(target: "nokkvi::auth", "Resuming session for {}@{}", session.username, session.server_url);
                // Show the session's username: config.toml's, or the stored
                // owner's (`resume_identity` hands over no session without
                // one). Never read it out of the credential, which an API
                // key credential doesn't hold.
                self.login_page.username.clone_from(&session.username);
            }
            ResumeSource::Saved(owner) => {
                info!(target: "nokkvi::auth", "Resuming the saved session of {}@{}", owner.username, owner.server_url);
                // The form names where the switch is going, so a refused
                // session lands on it ready for that account's password.
                self.login_page
                    .prefill_for_account(&owner.server_url, &owner.username);
            }
        }

        // Mark the form busy for the duration of the resume so a manual
        // login attempt during the brief auto-login window is blocked by the
        // double-submit guard (two shells at once would both drive the
        // audio engine and the saved session). Cleared by on_login_success /
        // on_login_error via handle_login_result.
        self.login_page.login_in_progress = true;

        // Share the cached storage (the launch's handle, or a previous
        // session's); see the login attempt for why it is cloned, not taken.
        let cached = self.cached_storage.clone();
        // A switch from the login screen can be clicked while the session
        // before is still tearing down (after a logout, Add account…, or a
        // switch that needed a password): the resume starts after it has.
        let teardown = self.accounts.teardown_finished();

        Task::sip(
            iced::task::sipper(async move |progress| {
                let report = move |p| -> futures::future::BoxFuture<'static, ()> {
                    let mut progress = progress.clone();
                    Box::pin(async move { progress.send(p).await })
                };
                teardown.await;
                let shell = match cached {
                    Some(storage) => AppService::new_with_storage(storage).await,
                    None => AppService::new().await,
                }?;
                let (server_url, username, jwt_token, subsonic_credential) = match source {
                    ResumeSource::Stored(session) => (
                        session.server_url,
                        session.username,
                        session.jwt_token,
                        session.subsonic_credential,
                    ),
                    // Read here, not when the switch was clicked: the old
                    // session was parked in between, and this account's own
                    // session may have ended since the list was drawn.
                    ResumeSource::Saved(owner) => {
                        let session =
                            nokkvi_data::accounts::saved_session(shell.storage(), &owner)?
                                .ok_or(LoginFailure::PasswordNeeded)?;
                        (
                            owner.server_url,
                            owner.username,
                            session.jwt_token,
                            session.subsonic_credential,
                        )
                    }
                };
                shell
                    .auth()
                    .resume_session(server_url, username, jwt_token, subsonic_credential)
                    .await?;
                finish_login(shell, LoginKind::Resume, &report).await
            }),
            Message::LoginProgress,
            |r| Message::LoginResult(Box::new(r)),
        )
    }

    pub(crate) fn handle_login_result(
        &mut self,
        result: Result<crate::app_message::LoginSuccess, LoginFailure>,
    ) -> Task<Message> {
        match result {
            Ok(success) => {
                let crate::app_message::LoginSuccess {
                    shell,
                    resolved_url,
                    username,
                    user_id,
                    unreadable,
                    config_notice,
                } = success;
                // Persist the RESOLVED server URL (the candidate that actually
                // connected) so config save, SSE registration, and the resume
                // path all use it rather than the raw typed input.
                self.login_page.server_url = resolved_url;
                self.login_page.username = username;
                // The ownership gate's session half (compared against
                // `owner_id`, never owner names).
                self.session_user_id = user_id;
                info!(target: "nokkvi::auth", "Login successful");

                // Save server_url + username to config.toml (no password).
                // A broken config.toml is left untouched and reported, not
                // rewritten with just these two keys.
                if let Err(e) = nokkvi_data::credentials::save_credentials(
                    &self.login_page.server_url,
                    &self.login_page.username,
                ) {
                    warn!(" Failed to save credentials: {e:#}");
                    self.toast_warn(format!("Couldn't save login to config.toml: {e}"));
                }

                for problem in unreadable {
                    self.toast_error(problem);
                }
                // Each session reads config.toml again: a launch says once
                // what is wrong with it.
                if let Some(notice) = config_notice
                    && self.told_config_notice.as_ref() != Some(&notice)
                {
                    self.toast_error(notice.clone());
                    self.told_config_notice = Some(notice);
                }

                // The session's tokens are already saved, stamped with their
                // owner (`finish_login`): this is the account in use now.
                self.accounts.active = Some(nokkvi_data::credentials::SessionOwner {
                    server_url: self.login_page.server_url.clone(),
                    username: self.login_page.username.clone(),
                });
                // The launch's handle when it had one; else this session's,
                // for the account list and for the login after this one.
                if self.cached_storage.is_none() {
                    self.cached_storage = Some(shell.storage().session_view());
                }

                self.login_page.on_login_success();

                // Initialize visualizer with shared config for hot-reload
                let visualizer = widgets::visualizer::visualizer(
                    192,
                    self.visualizer_config.clone(),
                    self.milkdrop.shared.clone(),
                );
                self.milkdrop_build_library();
                // Connect audio callback to engine.
                let viz_callback: nokkvi_data::audio::VisualizerCallback =
                    std::sync::Arc::new(visualizer.audio_callback());

                self.visualizer = Some(visualizer);
                self.sync_visualizer_mode();

                let audio_engine = shell.audio_engine();
                // Hand the music-output bridge to the engine. The renderer owns
                // the music sink (rebuilt per-track at native rate in bit-perfect
                // mode) and publishes its mixer + IPC into the bridge; the SFX
                // engine + volume UI reach the current sink through it.
                let music_bridge = self.sfx_engine.music_bridge();
                // Push the canonical shared EqState alongside the bridge so the
                // renderer holds the live UI-owned atomics BEFORE the first
                // stream is created — otherwise a track that starts before the
                // async apply_player_settings task lands would track the
                // renderer's seeded default (always-disabled) atomics and
                // ignore a later EQ enable for that stream's lifetime.
                let eq_state = self.playback.eq_state.clone();
                shell
                    .task_manager()
                    .spawn("setup_audio", move || async move {
                        let mut engine = audio_engine.lock().await;
                        engine.set_visualizer_callback(viz_callback);
                        engine.set_music_bridge(music_bridge);
                        engine.set_eq_state(eq_state);
                    });

                self.app_service = Some(shell.clone());
                self.screen = Screen::Home;
                // This session's own generation: every `shell_task` result from
                // here on carries it, and a result from an earlier session is
                // dropped at the root (`Message::SessionScoped`).
                self.session_generation.bump();

                // Take the lap receiver from the shell (a track ended and the
                // same song plays again) and register it with the loop
                // subscription service (global OnceLock) so the `loop_sub` in
                // `subscription()` can receive lap events.
                if let Some(rx) = shell.take_loop_receiver() {
                    services::loop_subscription::register_receiver(rx);
                }
                if let Some(rx) = shell.take_queue_changed_receiver() {
                    services::queue_changed_subscription::register_receiver(rx);
                }
                if let Some(rx) = shell.take_task_status_receiver() {
                    services::task_subscription::register_receiver(rx);
                }

                // Register Navidrome SSE connection for library auto-refresh
                services::navidrome_sse::register(services::navidrome_sse::SseConnectionInfo {
                    server_url: self.login_page.server_url.clone(),
                    auth_gateway: shell.auth().clone(),
                });

                // Initialize scrobble state from persisted queue to prevent spurious
                // now-playing scrobbles on startup
                let init_scrobble_task = self.shell_task(
                    |shell| async move {
                        let queue_manager = shell.queue().queue_manager();
                        let qm = queue_manager.lock().await;
                        qm.current_index()
                            .and_then(|idx| qm.song_id_at(idx))
                            .and_then(|id| qm.get_song(id))
                            .map(|song| song.id.clone())
                    },
                    |song_id| Message::Playback(PlaybackMessage::InitializeScrobbleState(song_id)),
                );

                // Queue data and player settings are loaded eagerly here.
                // Library data loads (Albums, Artists, Songs, etc.) are deferred
                // to ViewPreferencesLoaded so the correct sort mode is applied
                // *before* the first API request — prevents a race where
                // default-sort results overwrite correctly-sorted data.
                // Note: PlayerSettingsLoaded may also trigger a load for start_view
                // to avoid an empty-state flash before prefs arrive.
                // Every post-login load is a `shell_task`, so it is stamped
                // with this session's generation (see `session_generation`).
                return Task::batch([
                    Task::done(Message::LoadQueue), // Queue is always needed (sort-independent)
                    self.shell_task(
                        |shell| async move { shell.settings().get_player_settings().await },
                        |settings| {
                            Message::Playback(PlaybackMessage::PlayerSettingsLoaded(Box::new(
                                settings,
                            )))
                        },
                    ),
                    self.shell_task(
                        |shell| async move { shell.settings().get_view_preferences().await },
                        Message::ViewPreferencesLoaded,
                    ),
                    self.shell_task(
                        |shell| async move { shell.settings().get_hotkey_config().await },
                        Message::HotkeyConfigUpdated,
                    ),
                    init_scrobble_task,
                    self.shell_task(
                        |shell| async move { shell.auth().fetch_server_version().await.ok() },
                        Message::ServerVersionFetched,
                    ),
                    // What nokkvi's player row on the server forces, for the
                    // read-only Streaming Quality row (asked again whenever
                    // Settings opens).
                    self.fetch_player_override_task(),
                    self.shell_task(
                        |shell| async move {
                            let names = shell.auth().fetch_open_subsonic_extensions().await.ok();
                            // The engine learns `transcodeOffset` here; a
                            // failed probe leaves it off (no offset seeks).
                            if let Some(names) = &names {
                                shell.playback().apply_server_extensions(names).await;
                            }
                            (names, shell.auth().sends_api_key().await)
                        },
                        |(names, sends_api_key)| extensions_fetched_message(names, sends_api_key),
                    ),
                    // Fetch the multi-library list at login so the nav-bar
                    // trigger knows the count (and hides itself when
                    // N<=1). The persisted selection is already in memory
                    // (AppService::new_with_storage, or the session claim
                    // after an owner switch); this refresh prunes any
                    // now-deleted libraries from it against the live server.
                    self.shell_task(
                        |shell| async move { shell.refresh_libraries().await },
                        |result: anyhow::Result<Vec<nokkvi_data::types::library::Library>>| {
                            match result {
                                Ok(libs) => Message::Library(
                                    crate::app_message::LibraryMessage::Loaded(libs),
                                ),
                                Err(e) => {
                                    // This runs on EVERY login, so a rejected
                                    // token here must route to the session-
                                    // expired teardown rather than a generic
                                    // toast that leaves a dead session looking
                                    // alive.
                                    if let Some(msg) =
                                        crate::update::components::session_expired_message(&e)
                                    {
                                        return msg;
                                    }
                                    Message::Library(
                                        crate::app_message::LibraryMessage::LoadFailed(format!(
                                            "{e:#}"
                                        )),
                                    )
                                }
                            }
                        },
                    ),
                    // Sweep stray smart-playlist draft workspaces once per
                    // auth — including the re-login after a 401, the exact
                    // moment the own-pid orphan arm exists for.
                    self.orphan_sweep_task(shell),
                    // The login may have added this account or brought its
                    // session back: show the list as storage has it now.
                    self.reload_accounts_task(),
                ]);
            }
            Err(LoginFailure::Failed(e)) => {
                error!(target: "nokkvi::auth", "Login failed: {e}");
                self.login_page.on_login_error(format!("Login failed: {e}"));
            }
            // The resume's session check came back refused: the form takes
            // the new password, never having shown the home screen.
            Err(LoginFailure::SessionEnded) => {
                info!(target: "nokkvi::auth", "The server no longer takes the saved session");
                self.login_page.on_session_ended();
                self.toast_info("Session expired. Please log in again.");
            }
            // A switch found nothing saved for the account: same form, no
            // session was tried.
            Err(LoginFailure::PasswordNeeded) => {
                info!(target: "nokkvi::auth", "No saved session for that account");
                self.login_page.on_session_ended();
                self.toast_info("Enter the password for this account.");
            }
        }
        // A refused resume cleared that account's saved session: its row
        // reads "password needed" now.
        self.reload_accounts_task()
    }

    /// Handles clicking an inline link (like Artist or Album) from a slot text column.
    pub(crate) fn handle_navigate_and_filter(
        &mut self,
        view: crate::View,
        filter: nokkvi_data::types::filter::LibraryFilter,
    ) -> Task<Message> {
        self.cancel_pending_expand();
        let switch_task = self.handle_switch_view(view);

        // Defocus search input
        if let Some(page) = self.current_view_page_mut() {
            page.common_mut().search_input_focused = false;
        }

        // Set the active filter on the target view and update search display text
        let display = filter.display_text();
        match view {
            View::Albums => {
                self.albums_page.common.active_filter = Some(filter);
                self.albums_page.common.search_query = display;
            }
            View::Songs => {
                self.songs_page.common.active_filter = Some(filter);
                self.songs_page.common.search_query = display;
            }
            View::Artists => {
                self.artists_page.common.active_filter = Some(filter);
                self.artists_page.common.search_query = display;
            }
            View::Genres => {
                self.genres_page.common.active_filter = Some(filter);
                self.genres_page.common.search_query = display;
            }
            View::Queue
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => {}
        }

        // Trigger a data reload with the active filter
        let load_task = match view {
            View::Albums => Task::done(Message::LoadAlbums),
            View::Songs => Task::done(Message::LoadSongs),
            View::Artists => Task::done(Message::LoadArtists),
            View::Genres => Task::done(Message::LoadGenres),
            View::Queue
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => Task::none(),
        };

        Task::batch([switch_task, load_task])
    }

    /// Cross-view navigation that lands in a library view with a free-text
    /// search applied — the "See all" affordance on a Harbour search-result
    /// group. Unlike [`Self::handle_navigate_and_filter`] (which carries a
    /// typed `LibraryFilter`), this sets the target view's plain search query
    /// and forces a reload so the server re-queries with it. Works for all five
    /// searchable library views (Playlists included, which `NavigateAndFilter`
    /// never supported).
    pub(crate) fn handle_navigate_with_search(
        &mut self,
        view: View,
        query: String,
    ) -> Task<Message> {
        let switch_task = self.handle_switch_view(view);
        let load_task = match view {
            View::Albums => {
                self.albums_page.common.active_filter = None;
                self.albums_page.common.search_query = query;
                Task::done(Message::LoadAlbums)
            }
            View::Artists => {
                self.artists_page.common.active_filter = None;
                self.artists_page.common.search_query = query;
                Task::done(Message::LoadArtists)
            }
            View::Songs => {
                self.songs_page.common.active_filter = None;
                self.songs_page.common.search_query = query;
                Task::done(Message::LoadSongs)
            }
            View::Genres => {
                self.genres_page.common.active_filter = None;
                self.genres_page.common.search_query = query;
                Task::done(Message::LoadGenres)
            }
            View::Playlists => {
                self.playlists_page.common.active_filter = None;
                self.playlists_page.common.search_query = query;
                Task::done(Message::LoadPlaylists)
            }
            // Non-searchable targets: just the view switch.
            View::Queue | View::Radios | View::Harbour | View::Settings | View::PlaylistEditor => {
                Task::none()
            }
        };
        Task::batch([switch_task, load_task])
    }

    /// Cross-view navigation that lands in the Albums view, clears any active
    /// search/filter, and primes a "find-and-expand" target. The albums load
    /// handlers consume the target after each page arrives — paging through
    /// the unfiltered list until the album appears, then dispatching
    /// `FocusAndExpand` so its tracks render inline.
    pub(crate) fn handle_navigate_and_expand_album(&mut self, album_id: String) -> Task<Message> {
        let pending = crate::state::PendingExpand::Album {
            album_id,
            for_browsing_pane: false,
        };
        let kept = self.prime_expand(pending.clone());
        // Clearing `library.albums` above flips `is_empty()` to true, so
        // handle_switch_view's Albums arm dispatches LoadAlbums for us.
        let switch_task = self.handle_switch_view(View::Albums);
        let find = self.go_on_finding(kept, Task::none());
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Browsing-pane variant of `handle_navigate_and_expand_album` — switches
    /// the browsing panel to its Albums tab and runs the same find chain
    /// without disrupting the top-pane Queue.
    pub(crate) fn handle_browser_pane_navigate_and_expand_album(
        &mut self,
        album_id: String,
    ) -> Task<Message> {
        let pending = crate::state::PendingExpand::Album {
            album_id,
            for_browsing_pane: true,
        };
        let kept = self.prime_expand(pending.clone());
        let switch_task = self.handle_browsing_panel_message(
            crate::views::BrowsingPanelMessage::SwitchView(crate::views::BrowsingView::Albums),
        );
        let find = self.go_on_finding(kept, Task::done(Message::LoadAlbums));
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Single source of truth for the navigate-and-expand priming step.
    /// Resets the matching page (search, expansion, viewport, selection),
    /// drops the corresponding library buffer, clears the center-only flag,
    /// and installs `pending` as the active target. Thin wrapper around the
    /// free-function `prime_expand_target` so callers can stay method-chained.
    fn prime_expand(&mut self, pending: crate::state::PendingExpand) -> bool {
        prime_expand_target(self, pending)
    }

    /// Look for the primed target among the rows a list kept, or load on after
    /// them ([`Self::find_in_kept`]); a load on its way looks when it lands.
    /// With no rows kept, `fresh` loads them.
    fn go_on_finding(&mut self, kept: bool, fresh: Task<Message>) -> Task<Message> {
        if !kept {
            return fresh;
        }
        let Some(target) = &self.pending_expand.target else {
            return Task::none();
        };
        let found = match target {
            crate::state::PendingExpand::Album { .. } if !self.library.albums.is_loading() => {
                self.find_in_kept::<AlbumSpec>(Self::reload_for_find::<AlbumsTarget>)
            }
            crate::state::PendingExpand::Artist { .. } if !self.library.artists.is_loading() => {
                self.find_in_kept::<ArtistSpec>(Self::reload_for_find::<ArtistsTarget>)
            }
            crate::state::PendingExpand::Genre { .. } if !self.library.genres.is_loading() => {
                self.find_in_kept::<GenreSpec>(|app| app.load_genres(true))
            }
            crate::state::PendingExpand::Song { .. } if !self.library.songs.is_loading() => {
                self.find_in_kept::<SongSpec>(Self::reload_for_find::<SongsTarget>)
            }
            crate::state::PendingExpand::Album { .. }
            | crate::state::PendingExpand::Artist { .. }
            | crate::state::PendingExpand::Genre { .. }
            | crate::state::PendingExpand::Song { .. } => None,
        };
        found.unwrap_or_else(Task::none)
    }

    /// Look among the rows a list kept. When those are all the server had and
    /// the target is none of them, it may be newer than they are: `reload`
    /// asks once more, and the answer is looked through as it lands.
    fn find_in_kept<S: ResolveSpec>(
        &mut self,
        reload: fn(&mut Self) -> Task<Message>,
    ) -> Option<Task<Message>> {
        let library = S::library(&self.library);
        let target = S::target_id(self.pending_expand.target.as_ref()?)?;
        let is_here = |item| S::match_target(item, &target).is_some();
        if library.fully_loaded() && !library.iter().any(is_here) {
            return Some(reload(self));
        }
        self.try_resolve_pending_expand_with::<S>()
    }

    /// The rows of a paged list again, on show until the answer; from the top
    /// where the list is too long for that.
    fn reload_for_find<T: PagedTarget>(&mut self) -> Task<Message> {
        let reload = self.background_reload::<T>();
        T::load_list(self, reload)
    }

    /// Drop the in-flight find-and-expand chain (whichever kind) plus any
    /// pending top-pin. Called from cancellation hooks (search edit, sort
    /// change, navigation away, refresh) so the chain doesn't continue
    /// after the user has moved on. The pin only outlives the target by
    /// the brief window between `try_resolve` and the corresponding
    /// `set_children`, so unconditional pin clearing is correct here.
    pub(crate) fn cancel_pending_expand(&mut self) {
        self.pending_expand = crate::state::PendingExpandState::default();
    }

    /// Genre-side mirror of `handle_navigate_and_expand_album`. The find
    /// chain is single-shot since genres don't paginate.
    pub(crate) fn handle_navigate_and_expand_genre(&mut self, genre_name: String) -> Task<Message> {
        let pending = crate::state::PendingExpand::Genre {
            genre_name,
            for_browsing_pane: false,
        };
        let kept = self.prime_expand(pending.clone());
        let switch_task = self.handle_switch_view(View::Genres);
        let find = self.go_on_finding(kept, Task::none());
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Browsing-pane variant of `handle_navigate_and_expand_genre`.
    pub(crate) fn handle_browser_pane_navigate_and_expand_genre(
        &mut self,
        genre_name: String,
    ) -> Task<Message> {
        let pending = crate::state::PendingExpand::Genre {
            genre_name,
            for_browsing_pane: true,
        };
        let kept = self.prime_expand(pending.clone());
        let switch_task = self.handle_browsing_panel_message(
            crate::views::BrowsingPanelMessage::SwitchView(crate::views::BrowsingView::Genres),
        );
        let find = self.go_on_finding(kept, Task::done(Message::LoadGenres));
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Genre-side mirror of `try_resolve_pending_expand_album`. Single-shot:
    /// once the load completes, the target is either in the buffer or
    /// genuinely not in the library — there are no further pages to await.
    ///
    /// Match is by `name`, not `id`. Navidrome's `/api/genre` returns tag-id
    /// hashes that differ from the display names, but the click sites only
    /// have access to the displayed string (`extra_value` / `genre`) — that's
    /// the dispatched target.
    ///
    /// The resolved internal id IS what we store in the pin, though, because
    /// the downstream `GenresMessage::AlbumsLoaded(genre_id, …)` carries
    /// that internal id — the post-hook in `handle_genres` matches against
    /// it to decide whether to re-pin the highlight.
    pub(crate) fn try_resolve_pending_expand_genre(&mut self) -> Option<Task<Message>> {
        self.try_resolve_pending_expand_with::<crate::update::GenreSpec>()
    }

    /// Artist-side mirror of `handle_navigate_and_expand_album`. Lands on
    /// the Artists view, clears any active search/filter, and primes a
    /// find-and-expand target. The artists load handlers consume it after
    /// each page arrives.
    pub(crate) fn handle_navigate_and_expand_artist(&mut self, artist_id: String) -> Task<Message> {
        let pending = crate::state::PendingExpand::Artist {
            artist_id,
            for_browsing_pane: false,
        };
        let kept = self.prime_expand(pending.clone());
        let switch_task = self.handle_switch_view(View::Artists);
        let find = self.go_on_finding(kept, Task::none());
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Browsing-pane variant of `handle_navigate_and_expand_artist`.
    pub(crate) fn handle_browser_pane_navigate_and_expand_artist(
        &mut self,
        artist_id: String,
    ) -> Task<Message> {
        let pending = crate::state::PendingExpand::Artist {
            artist_id,
            for_browsing_pane: true,
        };
        let kept = self.prime_expand(pending.clone());
        let switch_task = self.handle_browsing_panel_message(
            crate::views::BrowsingPanelMessage::SwitchView(crate::views::BrowsingView::Artists),
        );
        let find = self.go_on_finding(kept, Task::done(Message::LoadArtists));
        Task::batch([switch_task, find, pending_expand_timeout_task(pending)])
    }

    /// Artist-side mirror of `try_resolve_pending_expand_album`. After each
    /// artists page lands, look for the pending target in `library.artists`
    /// and either dispatch FocusAndExpand at the right viewport position,
    /// give up if fully loaded, wait if still loading, or kick the next
    /// page (force-loaded) if more remain.
    pub(crate) fn try_resolve_pending_expand_artist(&mut self) -> Option<Task<Message>> {
        self.try_resolve_pending_expand_with::<crate::update::ArtistSpec>()
    }

    /// After each albums page lands, look for the pending expand target in
    /// `library.albums`. Returns `Some(task)` if the helper acted (found and
    /// dispatched, fully-loaded miss, or kicked the next page) and `None` if
    /// it should be retried after the next page arrives. Albums force-load
    /// pages until the buffer is exhausted; CenterOnPlaying (Shift+C) centers
    /// the row without dispatching FocusAndExpand.
    pub(crate) fn try_resolve_pending_expand_album(&mut self) -> Option<Task<Message>> {
        self.try_resolve_pending_expand_with::<crate::update::AlbumSpec>()
    }

    /// Fired ~2s after a navigate-and-expand handler primes a chain. Compares
    /// the carried `PendingExpand` against the currently pending target via
    /// `pending_expand_timeout_toast` and surfaces a "Finding {entity}…" toast
    /// when they still match — so stale timeouts from superseded clicks stay
    /// silent. Always returns `Task::none()` (the toast is a side effect on
    /// `app.toast`).
    pub(crate) fn handle_pending_expand_timeout(
        &mut self,
        pending: crate::state::PendingExpand,
    ) -> Task<Message> {
        pending_expand_timeout_toast(self, &pending);
        Task::none()
    }

    /// Song-side mirror of `try_resolve_pending_expand_album`. Songs aren't
    /// expandable, so this always centers and never dispatches a
    /// `FocusAndExpand` — `pending_expand.center_only` is implicit here.
    /// `SongSpec::focus_and_expand` returns `None`, which the generic body
    /// treats as effective-center-only (no top pin, viewport_offset = idx).
    pub(crate) fn try_resolve_pending_expand_song(&mut self) -> Option<Task<Message>> {
        self.try_resolve_pending_expand_with::<crate::update::SongSpec>()
    }

    /// CenterOnPlaying (Shift+C) fallback: clear the matching view's search
    /// and filter, drop its loaded buffer, install a center-only
    /// `PendingExpand` target, and kick the find chain. The chain force-loads
    /// pages until the playing item appears, then centers it without
    /// dispatching FocusAndExpand. `PendingExpand::load_message` picks the
    /// right `Message::Load*` for the carried variant — Albums/Artists/Songs
    /// paginate, Genres is single-shot under the hood.
    pub(crate) fn start_center_on_playing_chain(
        &mut self,
        pending: crate::state::PendingExpand,
    ) -> Task<Message> {
        let load = pending.load_message();
        let kept = self.prime_expand(pending.clone());
        self.pending_expand.center_only = true;
        let find = self.go_on_finding(kept, Task::done(load));
        Task::batch([find, pending_expand_timeout_task(pending)])
    }

    /// Handles cross-view navigation specifically intercepted from within the right-side browsing pane.
    /// Operates identically to `handle_navigate_and_filter` but targets `BrowsingPane` tab state
    /// rather than disrupting the main structural `current_view` state (which stays as Queue).
    pub(crate) fn handle_browser_pane_navigate_and_filter(
        &mut self,
        view: crate::View,
        filter: nokkvi_data::types::filter::LibraryFilter,
    ) -> Task<Message> {
        self.cancel_pending_expand();
        let browse_view = match view {
            View::Albums => Some(crate::views::BrowsingView::Albums),
            View::Songs => Some(crate::views::BrowsingView::Songs),
            View::Artists => Some(crate::views::BrowsingView::Artists),
            View::Genres => Some(crate::views::BrowsingView::Genres),
            View::Queue
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => None,
        };

        let Some(bv) = browse_view else {
            return Task::none();
        };

        let switch_task =
            self.handle_browsing_panel_message(crate::views::BrowsingPanelMessage::SwitchView(bv));

        // Defocus search input
        if let Some(page) = self.current_view_page_mut() {
            page.common_mut().search_input_focused = false;
        }

        // Set the active filter on the target view and update search display text
        let display = filter.display_text();
        match view {
            View::Albums => {
                self.albums_page.common.active_filter = Some(filter);
                self.albums_page.common.search_query = display;
            }
            View::Songs => {
                self.songs_page.common.active_filter = Some(filter);
                self.songs_page.common.search_query = display;
            }
            View::Artists => {
                self.artists_page.common.active_filter = Some(filter);
                self.artists_page.common.search_query = display;
            }
            View::Genres => {
                self.genres_page.common.active_filter = Some(filter);
                self.genres_page.common.search_query = display;
            }
            View::Queue
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => {}
        }

        // Trigger a data reload with the active filter
        let load_task = match view {
            View::Albums => Task::done(Message::LoadAlbums),
            View::Songs => Task::done(Message::LoadSongs),
            View::Artists => Task::done(Message::LoadArtists),
            View::Genres => Task::done(Message::LoadGenres),
            View::Queue
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => Task::none(),
        };

        Task::batch([switch_task, load_task])
    }
}

/// The message for a login's OpenSubsonic extension probe. A session that
/// sends an API key to a server whose list has no `apiKeyAuthentication`
/// (an older Navidrome after a rollback) is dead, since every `/rest` request
/// fails with "missing parameter u": it ends, and the next login uses the
/// token pair. Only a non-empty list counts as the server's answer; a failed
/// probe proves nothing.
pub(crate) fn extensions_fetched_message(
    names: Option<Vec<String>>,
    sends_api_key: bool,
) -> Message {
    let takes_no_keys = names.as_ref().is_some_and(|names| {
        !names.is_empty()
            && !names
                .iter()
                .any(|name| name == nokkvi_data::services::api_key::API_KEY_EXTENSION)
    });
    if sends_api_key && takes_no_keys {
        info!(target: "nokkvi::auth", "The server no longer takes API keys; ending the session");
        return Message::SessionExpired;
    }
    Message::OpenSubsonicExtensionsFetched(names)
}
