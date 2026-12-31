//! System tray event handlers.
//!
//! Translates `TrayEvent`s emitted by the ksni service into application
//! messages, and bridges window-close interception (`WindowCloseRequested`)
//! into either a window-destroy or a quit, depending on user settings.
//!
//! ## Why we destroy + reopen instead of hiding
//!
//! Wayland intentionally does not let an application hide its own surface —
//! the compositor controls visibility. `winit::Window::set_visible(false)`
//! is a documented no-op on Wayland, so `iced::window::set_mode(id, Hidden)`
//! does nothing on Hyprland / KDE / GNOME / sway. The only portable Wayland
//! pattern is to `iced::window::close(id)` on hide and
//! `iced::window::open(settings)` on show — the runtime stays alive across
//! the gap because `iced::daemon` (see `main.rs`) doesn't treat
//! "no windows" as an exit condition. Audio / MPRIS / tray subscriptions
//! all keep running while the window is gone.
//!
//! ## Bringing the window back
//!
//! [`Nokkvi::show_window`] is the one entry point for every caller that
//! wants the window back: the `show` IPC verb (which a bare second `nokkvi`
//! launch forwards), MPRIS `Raise`, the reopen half of the tray click, and a
//! login form that needs the user (`show_hidden_login_form`).
//! It checks `main_window_id` before anything else, because
//! `set_window_hidden(false)` opens a window unconditionally. When the
//! window is already open it can only flag it: `window::gain_focus` maps to
//! winit's Wayland `focus_window()`, which is empty, so the flag is
//! `request_user_attention` (an xdg_activation token the compositor turns
//! into an urgency hint).

use std::time::Duration;

use iced::{
    Task,
    window::{self, UserAttention},
};
use tracing::{debug, warn};

use crate::{
    Message, Nokkvi,
    services::tray::{TrayConnection, TrayEvent, TrayGone},
    update::needs::Needs,
};

impl TrayEvent {
    /// What the menu item needs before it acts (`update/needs.rs`).
    /// Exhaustive on purpose: a new item is placed here before it compiles.
    pub(crate) const fn needs(&self) -> Needs {
        match self {
            // The window, Private Mode and Quit answer on the login screen.
            Self::Connected(_) | Self::Activate | Self::TogglePrivateMode | Self::Quit => {
                Needs::Nothing
            }
            // Playback: nothing plays before a login.
            Self::PlayPause | Self::Next | Self::Previous => Needs::Session,
        }
    }
}

/// What [`Nokkvi::show_window`] did. The `show` IPC verb echoes it as
/// `{"window": <as_str()>}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShowOutcome {
    /// A window exists; it was flagged for attention, not reopened.
    AlreadyOpen,
    /// The window was closed to the tray; a fresh one is opening.
    Opened,
    /// No window yet but one is on its way (the boot gap, or a show that
    /// already opened one before its `WindowOpened` arrived); nothing done.
    Opening,
}

impl ShowOutcome {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AlreadyOpen => "already-open",
            Self::Opened => "opened",
            Self::Opening => "opening",
        }
    }
}

/// Maximum wall-clock time we are willing to spend in `request_shutdown` before
/// abandoning and proceeding to `iced::exit()` anyway. The OS cleans up after
/// process exit, so an incomplete shutdown is always better than a stuck UI.
const QUIT_BUDGET: Duration = Duration::from_millis(750);

// `request_shutdown` stops the engine, then drains tasks for up to
// `TASK_DRAIN_BUDGET`; both have to fit inside the quit timeout.
const _: () = assert!(
    nokkvi_data::services::task_manager::TASK_DRAIN_BUDGET.as_millis() < QUIT_BUDGET.as_millis()
);

impl Nokkvi {
    /// Handle a tray menu activation or icon click. A command checks its
    /// [`TrayEvent::needs`] first, then calls the same handler the player bar
    /// and the `nokkvi` verbs call.
    pub fn handle_tray(&mut self, event: TrayEvent) -> Task<Message> {
        if let Some(unmet) = self.unmet(event.needs()) {
            debug!(" Tray: ignored {event:?} ({})", unmet.reason());
            return Task::none();
        }
        match event {
            TrayEvent::Connected(connection) => {
                debug!(" Tray connected — storing handle");
                let title = if self.playback.title.is_empty() {
                    "Nokkvi".to_string()
                } else {
                    format!("{} — {}", self.playback.title, self.playback.artist)
                };
                let (playing, private) = (self.playback.playing, self.private_mode.is_on());
                self.tray_connection = Some(connection);
                self.tell_tray(|tray| tray.set_playing_state(playing, title));
                self.tell_tray(|tray| tray.set_private_mode(private));
                Task::none()
            }
            TrayEvent::Activate => self.toggle_window_visibility(),
            TrayEvent::PlayPause => self.handle_toggle_play(),
            TrayEvent::Next => self.handle_next_track(),
            TrayEvent::Previous => self.handle_prev_track(),
            TrayEvent::TogglePrivateMode => self.handle_toggle_private_mode(),
            TrayEvent::Quit => Task::done(Message::QuitApp),
        }
    }

    /// Tell the tray something, when there is one. Its thread ends without a
    /// tray to register with and when the icon is switched off; the handle
    /// goes with it here, and the next [`TrayEvent::Connected`] brings a new
    /// one.
    pub(crate) fn tell_tray(
        &mut self,
        tell: impl FnOnce(&mut TrayConnection) -> Result<(), TrayGone>,
    ) {
        if let Some(tray) = &mut self.tray_connection
            && tell(tray) == Err(TrayGone)
        {
            debug!(" Tray thread gone — dropping its handle");
            self.tray_connection = None;
        }
    }

    /// The hamburger's "Close to Tray": close the window into the tray, the
    /// way the tray's Show / Hide does.
    /// With the tray icon off nothing could reopen the window, so it stays.
    pub fn handle_close_to_tray(&mut self) -> Task<Message> {
        if !self.settings.show_tray_icon {
            debug!(" Close to Tray with the tray icon off — keeping the window");
            return Task::none();
        }
        self.set_window_hidden(true)
    }

    /// Window close (X button) interception. Destroys the window into the
    /// tray when `show_tray_icon && close_to_tray`, otherwise begins the
    /// bounded async shutdown sequence and then exits.
    ///
    /// Destroying (vs. hiding) is required for Wayland — see the module
    /// docs above.
    ///
    /// On the quit path, `Task::perform` runs `AppService::request_shutdown`
    /// under a `QUIT_BUDGET` timeout. The callback always dispatches
    /// `Message::ShutdownComplete` regardless of whether the timeout fired —
    /// the OS reaps anything left after process exit anyway.
    pub fn handle_window_close_requested(&mut self, id: window::Id) -> Task<Message> {
        if self.settings.show_tray_icon && self.settings.close_to_tray {
            debug!(" Close requested → destroying window (will reopen via tray)");
            // Theater Mode must not greet the next window.
            self.exit_theater_for_closing_window();
            self.milkdrop_on_window_closed();
            self.lifted_bar_window_closed();
            self.tray_window_hidden = true;
            self.main_window_id = None;
            self.window.focused = false;
            window::close(id)
        } else {
            self.handle_quit_app()
        }
    }

    /// Quit: the app menu's, the tray's, and the X button's when it doesn't
    /// close to the tray. Begins the bounded shutdown, which ends in the exit.
    pub fn handle_quit_app(&mut self) -> Task<Message> {
        debug!(" Quit → beginning bounded shutdown sequence");
        // Theater Mode must not linger into exit.
        self.exit_theater_for_closing_window();
        self.milkdrop_on_window_closed();
        self.end_recorded_plays();
        self.begin_shutdown()
    }

    /// Fire the async shutdown future and map its completion to
    /// [`Message::ShutdownComplete`].
    ///
    /// If `app_service` is not yet initialised (e.g. window closed during
    /// login), the engine teardown is skipped but the MPRIS art cache is
    /// still cleared. A tick that resolves art after the clear can still
    /// write one file before exit; the next launch's dead-pid sweep removes
    /// it.
    fn begin_shutdown(&self) -> Task<Message> {
        let service = self.app_service.clone();
        Task::perform(
            async move {
                if let Some(svc) = service {
                    match tokio::time::timeout(QUIT_BUDGET, svc.request_shutdown()).await {
                        Ok(()) => {
                            debug!(" [SHUTDOWN] Completed within budget");
                        }
                        Err(_elapsed) => {
                            warn!(
                                " [SHUTDOWN] Timed out after {}ms — proceeding to exit",
                                QUIT_BUDGET.as_millis()
                            );
                        }
                    }
                } else {
                    debug!(" [SHUTDOWN] No active app_service");
                }
                // Sweep this PID's MPRIS art cache file(s) so a clean exit
                // doesn't leave the last-played track's art behind for the
                // next launch's dead-pid sweep to find. Cheap no-op if state
                // is empty.
                crate::services::mpris_art_writer::clear().await;
            },
            |()| Message::ShutdownComplete,
        )
    }

    pub fn handle_window_opened(&mut self, id: window::Id) -> Task<Message> {
        // Daemon mode: a fresh open after close-to-tray creates a window with
        // a new id. Always replace, then mark the app as visible again.
        self.main_window_id = Some(id);
        self.tray_window_hidden = false;
        // Auto-focus the first empty login field once the surface actually
        // exists (covers cold start and a tray re-open while logged out).
        if self.screen == crate::Screen::Login {
            return Task::done(Message::Login(crate::views::LoginMessage::FocusFirstField));
        }
        Task::none()
    }

    /// Bring the main window back. The single entry point for every caller
    /// that wants the window shown (see the module docs); never open a window
    /// any other way. `main_window_id` is checked first: a live window is only
    /// flagged, whatever `tray_window_hidden` says.
    pub(crate) fn show_window(&mut self) -> (Task<Message>, ShowOutcome) {
        if let Some(id) = self.main_window_id {
            debug!(" Show requested — window already open, requesting attention");
            let task = window::request_user_attention(id, Some(UserAttention::Informational));
            return (task, ShowOutcome::AlreadyOpen);
        }
        if self.tray_window_hidden {
            return (self.set_window_hidden(false), ShowOutcome::Opened);
        }
        debug!(" Show requested — a window is already opening, nothing to do");
        (Task::none(), ShowOutcome::Opening)
    }

    fn toggle_window_visibility(&mut self) -> Task<Message> {
        if self.tray_window_hidden {
            self.show_window().0
        } else {
            self.set_window_hidden(true)
        }
    }

    /// Destroy (`true`) or open (`false`) the main window. The open half is
    /// unconditional, so it is reached only through [`Self::show_window`].
    fn set_window_hidden(&mut self, hidden: bool) -> Task<Message> {
        if hidden {
            // Destroy the window. main_window_id is consumed; the next show
            // path opens a fresh window with a new id (delivered via the
            // open_events subscription → handle_window_opened).
            self.exit_theater_for_closing_window();
            self.milkdrop_on_window_closed();
            self.lifted_bar_window_closed();
            let Some(id) = self.main_window_id.take() else {
                debug!(" Tray hide requested but no main window — nothing to close");
                return Task::none();
            };
            self.tray_window_hidden = true;
            // It may get no word of it, and the next window is another one.
            self.window.focused = false;
            window::close(id)
        } else {
            // Open a fresh window. handle_window_opened will set
            // main_window_id and clear tray_window_hidden once it arrives,
            // but we flip the flag here too so a rapid second Activate
            // (before WindowOpened arrives) reads the right intent.
            debug!(" Tray show requested — opening new window");
            self.tray_window_hidden = false;
            let (_id, open_task) = window::open(crate::main_window_settings());
            open_task.discard()
        }
    }
}
