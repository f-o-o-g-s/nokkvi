//! Login Page Component
//!
//! Self-contained login screen with form inputs and authentication.
//! Uses message bubbling pattern to communicate login actions to root.
//!
//! The layout is responsive (mirroring the rest of the app): a centered card
//! that reflows between a two-pane "branding + form" arrangement on wide windows
//! and a single stacked column on narrow ones — directly analogous to how the
//! slot-list artwork column appears/hides by width. The whole card lives inside
//! a `scrollable`, so a window that is too short to fit it scrolls instead of
//! culling the Login button (important under tiling compositors like Hyprland,
//! which force windows below any min-size the app requests).
//!
//! Above the form, the saved accounts (`AccountsState::rows()`, borrowed
//! through [`LoginViewData`]) let someone with several accounts pick one
//! instead of typing: a row switches to it (`AccountsMessage::Switch`), and
//! its X opens an inline confirm before it is removed. The list takes no
//! clicks while a login, resume or switch runs, and is mouse-only, so Tab
//! still walks just the three fields.

use iced::{
    Alignment, Color, Element, Length, Padding, Task, Widget as _,
    event::Event,
    keyboard,
    keyboard::key,
    widget::{
        Column, Space, column, container, mouse_area, responsive, row, scrollable, space, svg,
        text, text_input,
    },
};
use nokkvi_data::{accounts::SavedAccount, credentials::SessionOwner};

use crate::{
    embedded_svg,
    state::{AccountRow, REMOVE_ACCOUNT_NOTE},
    theme,
    widgets::{
        focus_adjacent_text_input, focus_text_input,
        hover_overlay::HoverOverlay,
        modal_button::modal_icon_button,
        sizes::{MODAL_ICON_BUTTON_SIZE, MODAL_ICON_SIZE_SMALL},
        text_field::text_field,
    },
};

// ============================================================================
// Layout constants
// ============================================================================

/// Stable `text_input` ids — let the form auto-focus the first empty field and
/// keep focus traversal deterministic across reflows.
const LOGIN_SERVER_INPUT_ID: &str = "login_server_input";
const LOGIN_USERNAME_INPUT_ID: &str = "login_username_input";
const LOGIN_PASSWORD_INPUT_ID: &str = "login_password_input";

/// Width at/above which the card switches to the two-pane (branding | form)
/// layout. Below it, the card stacks to a single column.
const LOGIN_TWO_PANE_MIN_WIDTH: f32 = 720.0;
/// Width cap for the single-column card; it shrinks below this on narrow
/// windows but never grows past it on wide ones.
const LOGIN_CARD_MAX_WIDTH: f32 = 420.0;
/// Floor for the single-column card width on very narrow windows. Kept low so
/// the card keeps shrinking (rather than overflowing the viewport) when a
/// tiling compositor forces a very narrow window — the scrollable is
/// vertical-only, so a too-wide card would clip horizontally.
const LOGIN_CARD_MIN_WIDTH: f32 = 120.0;
/// Width cap for the wider two-pane card.
const LOGIN_TWO_PANE_MAX_WIDTH: f32 = 760.0;
/// Breathing room between the card and the window edges.
const LOGIN_PAGE_PAD: f32 = 24.0;
/// Viewport heights at/above which the card is dead-centered vertically; below
/// these it is top-aligned inside the scrollable so nothing clips. Set
/// generously above the tallest the card can be (error line + cleartext warning
/// both shown) so we bias toward the scroll path rather than risk clipping the
/// centered (non-scrolling) card.
const LOGIN_FIT_HEIGHT_SINGLE: f32 = 760.0;
const LOGIN_FIT_HEIGHT_TWO_PANE: f32 = 520.0;

/// Height of one saved-account row (username over server, one line each).
const ACCOUNT_ROW_HEIGHT: f32 = 48.0;
/// Gap between saved-account rows.
const ACCOUNT_ROW_SPACING: f32 = 4.0;
/// Rows the saved-account list shows before it scrolls inside a capped
/// height, so a long list never pushes the form off the card.
const ACCOUNT_ROWS_VISIBLE: usize = 4;
/// The saved-account section's heading, divider and gaps, for the fit
/// heights above (generous, like them).
const ACCOUNT_SECTION_CHROME: f32 = 100.0;
/// The remove confirm under the list, for the fit heights: its note wraps to
/// six or so lines in the narrow form pane.
const ACCOUNT_CONFIRM_HEIGHT: f32 = 200.0;
/// Ink alpha of the rows that are not connecting while a login, resume or
/// switch runs: they take no clicks then.
const ACCOUNT_BUSY_ALPHA: f32 = 0.45;
/// How strongly a row tag's outline shows next to its ink (as the slot
/// list's title tags).
const ACCOUNT_TAG_EDGE_ALPHA: f32 = 0.55;
/// The tag on the saved account a login, resume or switch is connecting to.
/// Login-screen only, beside the Login button's own "Connecting...".
const CONNECTING_TAG: &str = "connecting";

// ============================================================================
// Login State
// ============================================================================

/// Which field an error should highlight. `Credentials` highlights both the
/// username and password rows (a 401 can't tell which one was wrong).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginField {
    ServerUrl,
    Username,
    Password,
    Credentials,
}

/// A user-facing login error: the message to show plus the field to highlight.
#[derive(Debug, Clone)]
pub struct LoginError {
    pub message: String,
    pub field: Option<LoginField>,
}

impl LoginError {
    fn field(message: impl Into<String>, field: LoginField) -> Self {
        Self {
            message: message.into(),
            field: Some(field),
        }
    }

    /// Whether the given field should render with the error (danger) border.
    fn highlights(&self, field: LoginField) -> bool {
        match self.field {
            Some(LoginField::Credentials) => {
                matches!(field, LoginField::Username | LoginField::Password)
            }
            Some(f) => f == field,
            None => false,
        }
    }
}

/// Login page local state
#[derive(Debug, Clone)]
pub struct LoginPage {
    pub server_url: String,
    pub username: String,
    pub password: String,
    pub login_in_progress: bool,
    /// The login in flight waits out the server's failed-login lockout
    /// (`LoginProgress::WaitingOutLockout`); the form says so.
    pub waiting_out_lockout: bool,
    pub error: Option<LoginError>,
    /// The saved account whose remove button was pressed: the list asks
    /// before it forgets the account. `None` when no confirm is open.
    pub remove_confirm: Option<SessionOwner>,
}

impl Default for LoginPage {
    fn default() -> Self {
        Self {
            server_url: "http://localhost:4533".to_string(),
            username: String::new(),
            password: String::new(),
            login_in_progress: false,
            waiting_out_lockout: false,
            error: None,
            remove_confirm: None,
        }
    }
}

impl LoginPage {
    /// Logout: drop the password and any stale error / in-progress flag so
    /// re-login starts clean. The server URL and username stay pre-filled.
    pub fn reset_for_session(&mut self) {
        self.password.clear();
        self.error = None;
        self.login_in_progress = false;
        self.waiting_out_lockout = false;
        self.remove_confirm = None;
    }

    /// Initialize with pre-filled credentials (e.g., from saved auth)
    pub fn with_credentials(server_url: String, username: String, password: String) -> Self {
        Self {
            server_url,
            username,
            password,
            login_in_progress: false,
            waiting_out_lockout: false,
            error: None,
            remove_confirm: None,
        }
    }

    /// Fill the form in for a saved account: its server and username, no
    /// password and no stale error, so the first empty field is the password.
    pub fn prefill_for_account(&mut self, server_url: &str, username: &str) {
        server_url.clone_into(&mut self.server_url);
        username.clone_into(&mut self.username);
        self.password.clear();
        self.error = None;
        self.remove_confirm = None;
    }

    /// An empty form, for an account that is not saved yet.
    pub fn clear_for_new_account(&mut self) {
        self.server_url.clear();
        self.username.clear();
        self.password.clear();
        self.error = None;
        self.remove_confirm = None;
    }

    /// Close the remove confirm when the account it asks about is no longer
    /// saved (removed from the account switcher or the CLI meanwhile).
    pub fn forget_unsaved_remove_confirm(&mut self, accounts: &[SavedAccount]) {
        if self
            .remove_confirm
            .as_ref()
            .is_some_and(|owner| !accounts.iter().any(|account| account.is(owner)))
        {
            self.remove_confirm = None;
        }
    }

    /// The id of the first empty field, so the form can auto-focus on mount.
    fn first_focus_id(&self) -> &'static str {
        if self.server_url.trim().is_empty() {
            LOGIN_SERVER_INPUT_ID
        } else if self.username.trim().is_empty() {
            LOGIN_USERNAME_INPUT_ID
        } else {
            LOGIN_PASSWORD_INPUT_ID
        }
    }
}

// ============================================================================
// Messages
// ============================================================================

/// Messages for login page interactions
#[derive(Debug, Clone)]
pub enum LoginMessage {
    ServerUrlChanged(String),
    UsernameChanged(String),
    PasswordChanged(String),
    LoginPressed,
    /// Focus the first empty field (dispatched when the login screen mounts).
    FocusFirstField,
    /// A saved account's row was clicked: use that account.
    AccountPressed(SessionOwner),
    /// A saved account's remove button was pressed: ask first.
    RemoveAccountPressed(SessionOwner),
    /// The remove confirm's Remove button.
    RemoveConfirmed,
    /// The remove confirm's Cancel button (Escape too).
    RemoveCancelled,
    Event(Event),
}

// ============================================================================
// Actions
// ============================================================================

/// Actions that bubble up to root for authentication processing
#[derive(Debug, Clone)]
pub enum LoginAction {
    /// Request authentication with provided credentials
    AttemptLogin {
        server_url: String,
        username: String,
        password: String,
    },
    /// Use this saved account (`AccountsMessage::Switch`): a ready one
    /// resumes, one that needs its password fills the form in.
    SwitchAccount(SessionOwner),
    /// Forget this saved account (`AccountsMessage::Remove`), confirmed.
    RemoveAccount(SessionOwner),
    /// The login screen came up (a launch, a window opened, a session
    /// ended): root re-reads the clock the saved accounts' tags are judged
    /// against.
    Shown,
    None,
}

// ============================================================================
// View data
// ============================================================================

/// What the login screen borrows from root to draw.
#[derive(Debug, Clone, Default)]
pub struct LoginViewData<'a> {
    /// The saved accounts, as `AccountsState::rows()` gives them. Empty: the
    /// screen draws no list (a first run looks the way it always has).
    pub accounts: Vec<AccountRow<'a>>,
}

// ============================================================================
// Error classification
// ============================================================================

/// Map a raw login-failure string into a friendly message + the field to
/// blame. Keyed primarily on the auth service's own context strings (stable,
/// nokkvi-authored), with reqwest-internal markers as secondary fallbacks.
fn classify_login_error(raw: &str) -> LoginError {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("invalid username or password") || lower.contains("unauthorized") {
        LoginError::field(
            "Wrong username or password. Please try again.",
            LoginField::Credentials,
        )
    } else if lower.contains("invalid server response")
        || lower.contains("missing required authentication")
    {
        LoginError::field(
            "That doesn't look like a Navidrome server. Check the URL.",
            LoginField::ServerUrl,
        )
    } else if lower.contains("network error")
        || lower.contains("check your server url")
        || lower.contains("error sending request")
        || lower.contains("connection")
        || lower.contains("dns")
        || lower.contains("timed out")
        || lower.contains("timeout")
    {
        LoginError::field(
            "Can't reach the server. Check the URL and that it's running.",
            LoginField::ServerUrl,
        )
    } else {
        // "Authentication failed (Status: NNN)" and anything unexpected: show
        // the server's own message, stripped of any redundant prefix.
        let cleaned = raw.trim().trim_start_matches("Login failed:").trim();
        LoginError {
            message: if cleaned.is_empty() {
                "Login failed. Please try again.".to_string()
            } else {
                cleaned.to_string()
            },
            field: None,
        }
    }
}

// ============================================================================
// Update
// ============================================================================

impl LoginPage {
    /// Update internal state and return actions for root
    pub fn update(&mut self, message: LoginMessage) -> (Task<LoginMessage>, LoginAction) {
        match message {
            LoginMessage::ServerUrlChanged(url) => {
                self.server_url = url;
                (Task::none(), LoginAction::None)
            }
            LoginMessage::UsernameChanged(name) => {
                self.username = name;
                (Task::none(), LoginAction::None)
            }
            LoginMessage::PasswordChanged(pass) => {
                self.password = pass;
                (Task::none(), LoginAction::None)
            }
            LoginMessage::FocusFirstField => {
                (focus_text_input(self.first_focus_id()), LoginAction::Shown)
            }
            // The saved-account list is inert while a login, resume or
            // switch runs (the core ignores a switch then too).
            LoginMessage::AccountPressed(_)
            | LoginMessage::RemoveAccountPressed(_)
            | LoginMessage::RemoveConfirmed
                if self.login_in_progress =>
            {
                (Task::none(), LoginAction::None)
            }
            LoginMessage::AccountPressed(owner) => {
                (Task::none(), LoginAction::SwitchAccount(owner))
            }
            LoginMessage::RemoveAccountPressed(owner) => {
                self.remove_confirm = Some(owner);
                (Task::none(), LoginAction::None)
            }
            LoginMessage::RemoveConfirmed => match self.remove_confirm.take() {
                Some(owner) => (Task::none(), LoginAction::RemoveAccount(owner)),
                None => (Task::none(), LoginAction::None),
            },
            // The confirm's Cancel button,
            LoginMessage::RemoveCancelled
            // and Escape (a focused field lets it through: it only unfocuses).
            | LoginMessage::Event(Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Escape),
                ..
            })) => {
                self.remove_confirm = None;
                (Task::none(), LoginAction::None)
            }
            LoginMessage::LoginPressed => {
                // Guard against double-submit: a second Enter/click while the
                // first attempt is in flight would spawn an overlapping
                // AppService::new()/login() (risky with redb's exclusive lock).
                if self.login_in_progress {
                    return (Task::none(), LoginAction::None);
                }

                // Validate fields before attempting login, highlighting the
                // first offending field.
                if self.server_url.trim().is_empty() {
                    self.error = Some(LoginError::field(
                        "Server URL is required",
                        LoginField::ServerUrl,
                    ));
                    return (focus_text_input(LOGIN_SERVER_INPUT_ID), LoginAction::None);
                }
                if self.username.trim().is_empty() {
                    self.error = Some(LoginError::field(
                        "Username is required",
                        LoginField::Username,
                    ));
                    return (focus_text_input(LOGIN_USERNAME_INPUT_ID), LoginAction::None);
                }
                if self.password.is_empty() {
                    self.error = Some(LoginError::field(
                        "Password is required",
                        LoginField::Password,
                    ));
                    return (focus_text_input(LOGIN_PASSWORD_INPUT_ID), LoginAction::None);
                }

                self.login_in_progress = true;
                self.error = None;
                self.remove_confirm = None;
                (
                    Task::none(),
                    LoginAction::AttemptLogin {
                        server_url: self.server_url.clone(),
                        username: self.username.clone(),
                        password: self.password.clone(),
                    },
                )
            }
            LoginMessage::Event(Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Tab),
                modifiers,
                ..
            })) => (
                focus_adjacent_text_input(!modifiers.shift()),
                LoginAction::None,
            ),
            LoginMessage::Event(_) => (Task::none(), LoginAction::None),
        }
    }

    /// Called by root when login succeeds
    pub fn on_login_success(&mut self) {
        self.login_in_progress = false;
        self.waiting_out_lockout = false;
        self.error = None;
    }

    /// Called by root when a resume's session check came back refused: the
    /// form takes a login with no error on it. The password field has focus
    /// from launch, so whatever was typed while the check ran is kept.
    pub fn on_session_ended(&mut self) {
        self.login_in_progress = false;
        self.waiting_out_lockout = false;
        self.error = None;
    }

    /// Called by root when login fails
    pub fn on_login_error(&mut self, error: String) {
        self.login_in_progress = false;
        self.waiting_out_lockout = false;
        self.error = Some(classify_login_error(&error));
    }

    /// Called by root when the login in flight reports progress. A report
    /// that outlives its login (none is in flight) changes nothing.
    pub fn on_login_progress(&mut self, progress: crate::app_message::LoginProgress) {
        if !self.login_in_progress {
            return;
        }
        match progress {
            crate::app_message::LoginProgress::WaitingOutLockout => {
                self.waiting_out_lockout = true;
            }
        }
    }
}

// ============================================================================
// View
// ============================================================================

/// Border/styling for a login text input, turning the border danger-red when
/// the field is flagged by the current error.
fn login_input_appearance(status: text_input::Status, error: bool) -> text_input::Style {
    let border_color = if error {
        theme::danger_bright()
    } else if matches!(status, text_input::Status::Focused { .. }) {
        theme::accent()
    } else {
        theme::border()
    };
    text_input::Style {
        background: theme::bg0_hard().into(),
        border: iced::Border {
            color: border_color,
            width: 1.0,
            radius: theme::ui_radius_sm(),
        },
        placeholder: theme::fg4(),
        value: theme::fg0(),
        selection: theme::selection_color(),
    }
}

/// One labelled input row. `on_input` is the message constructor for the field;
/// every field submits on Enter so the user can hit Return from anywhere.
fn input_field<'a>(
    label: &'a str,
    placeholder: &'a str,
    value: &'a str,
    id: &'static str,
    secure: bool,
    error: bool,
    on_input: fn(String) -> LoginMessage,
) -> iced::widget::Column<Element<'a, LoginMessage>> {
    column![
        text(label)
            .size(13)
            .font(theme::ui_font())
            .color(theme::fg1()),
        text_field(placeholder, value, theme::ui_font(), |input| {
            input
                .id(id)
                .on_input(on_input)
                .on_submit(LoginMessage::LoginPressed)
                .secure(secure)
                .padding(12)
                .width(Length::Fill)
                .style(move |_theme, status| login_input_appearance(status, error))
        }),
    ]
    .spacing(5)
}

impl LoginPage {
    /// Build the login view
    pub fn view<'a>(&'a self, data: LoginViewData<'a>) -> Element<'a, LoginMessage> {
        let accounts_height =
            accounts_section_height(data.accounts.len(), self.remove_confirm.is_some());
        responsive(move |size| {
            let two_pane = size.width >= LOGIN_TWO_PANE_MIN_WIDTH;
            let card = self.card(two_pane, size.width, &data);

            let fits = if two_pane {
                size.height >= LOGIN_FIT_HEIGHT_TWO_PANE + accounts_height
            } else {
                size.height >= LOGIN_FIT_HEIGHT_SINGLE + accounts_height
            };

            // When the card provably fits, dead-center it both axes. When the
            // window is too short, top-align inside a scrollable so the Login
            // button is always reachable rather than clipped.
            let body: Element<'_, LoginMessage> = if fits {
                container(card)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .padding(LOGIN_PAGE_PAD)
                    .boxed()
            } else {
                scrollable(
                    container(card)
                        .width(Length::Fill)
                        .center_x(Length::Fill)
                        .padding(LOGIN_PAGE_PAD),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::settings_scrollable_style)
                .boxed()
            };

            let page: Element<'_, LoginMessage> = container(body)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_theme| container::Style {
                    background: Some(theme::bg0_hard().into()),
                    text_color: Some(theme::fg0()),
                    border: iced::Border::default(),
                    shadow: iced::Shadow::default(),
                    snap: false,
                })
                .boxed();
            page
        })
        .boxed()
    }

    /// Branding column: logo, wordmark, tagline. `logo_px` scales the mark for
    /// the two-pane (larger) vs single-column (smaller) arrangement.
    fn branding<'a>(
        logo_px: f32,
        title_px: f32,
    ) -> iced::widget::Column<Element<'a, LoginMessage>> {
        let logo_svg = crate::embedded_svg::themed_logo_svg();
        let logo_handle = iced::widget::svg::Handle::from_memory(logo_svg.into_bytes());
        let logo = iced::widget::svg(logo_handle)
            .width(Length::Fixed(logo_px))
            .height(Length::Fixed(logo_px));

        let title = text("Nokkvi")
            .size(title_px)
            .color(theme::fg0())
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold));

        let subtitle = text("A sturdy hull for the endless stream.")
            .size(14)
            .font(iced::font::Font {
                style: iced::font::Style::Italic,
                ..theme::ui_font()
            })
            .color(theme::fg3())
            .width(Length::Fill)
            .align_x(Alignment::Center);

        column![
            container(logo).width(Length::Fill).center_x(Length::Fill),
            title,
            subtitle,
        ]
        .spacing(8)
        .align_x(Alignment::Center)
    }

    /// The form pane: the saved accounts (when there are any) above the
    /// form. Always these two children, so the fields keep their place in
    /// the widget tree (and their focus) when the list comes or goes.
    fn form_pane<'a>(&'a self, data: &LoginViewData<'a>) -> Column<Element<'a, LoginMessage>> {
        column![self.saved_accounts(data), self.form()].width(Length::Fill)
    }

    /// The form column: the three fields, error line, and Login button.
    fn form(&self) -> iced::widget::Column<Element<'_, LoginMessage>> {
        let err = self.error.as_ref();
        let highlights = |field: LoginField| err.is_some_and(|e| e.highlights(field));

        // Server URL field, with an optional cleartext-HTTP advisory below it.
        let mut server_block = input_field(
            "Server URL",
            "http://navidrome.local:4533",
            &self.server_url,
            LOGIN_SERVER_INPUT_ID,
            false,
            highlights(LoginField::ServerUrl),
            LoginMessage::ServerUrlChanged,
        );
        if nokkvi_data::utils::server_url::is_cleartext_http_url(&self.server_url) {
            server_block = server_block.push(
                text("Unencrypted connection. Credentials will be sent in clear text.")
                    .size(11)
                    .font(theme::ui_font())
                    .color(theme::warning())
                    .width(Length::Fill)
                    .boxed(),
            );
        }

        let username_block = input_field(
            "Username",
            "Username",
            &self.username,
            LOGIN_USERNAME_INPUT_ID,
            false,
            highlights(LoginField::Username),
            LoginMessage::UsernameChanged,
        );

        let password_block = input_field(
            "Password",
            "Password",
            &self.password,
            LOGIN_PASSWORD_INPUT_ID,
            true,
            highlights(LoginField::Password),
            LoginMessage::PasswordChanged,
        );

        let mut form = column![server_block, username_block, password_block].spacing(16);

        if let Some(err) = err {
            form = form.push(
                text(&err.message)
                    .color(theme::danger_bright())
                    .size(13)
                    .font(theme::ui_font())
                    .width(Length::Fill)
                    .align_x(Alignment::Center)
                    .boxed(),
            );
        }

        if self.login_in_progress && self.waiting_out_lockout {
            form = form.push(
                text(
                    "Navidrome is pausing sign-ins for a few seconds after failed attempts. \
                     You're signed in as soon as it lifts.",
                )
                .color(theme::fg2())
                .size(13)
                .font(theme::ui_font())
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .boxed(),
            );
        }

        form.push(self.login_button())
    }

    /// The accent-filled Login button (doubles as the "Connecting…" indicator).
    fn login_button(&self) -> Element<'_, LoginMessage> {
        let label = if !self.login_in_progress {
            "Login"
        } else if self.waiting_out_lockout {
            "Waiting for the server..."
        } else {
            "Connecting..."
        };
        mouse_area(
            crate::widgets::hover_overlay::HoverOverlay::new(
                container(
                    text(label)
                        .font(theme::ui_font())
                        .width(Length::Fill)
                        .align_x(Alignment::Center),
                )
                .padding(14)
                .width(Length::Fill)
                .style(|_theme| container::Style {
                    background: Some(theme::accent().into()),
                    text_color: Some(theme::bg0_hard()),
                    border: iced::Border {
                        color: theme::accent_border_light(),
                        width: 1.0,
                        radius: theme::ui_radius_sm(),
                    },
                    shadow: iced::Shadow::default(),
                    snap: false,
                }),
            )
            .border_radius(theme::ui_radius_sm()),
        )
        .on_press(LoginMessage::LoginPressed)
        .interaction(iced::mouse::Interaction::Pointer)
        .boxed()
    }

    /// Version label, centered (shown at the bottom of the branding pane in
    /// two-pane mode and the bottom of the card in single-column mode).
    fn version_label<'a>() -> Element<'a, LoginMessage> {
        container(
            text(format!("v{}", env!("CARGO_PKG_VERSION")))
                .size(12)
                .font(theme::ui_font())
                .color(theme::fg4()),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .boxed()
    }

    /// The framed card: two-pane (branding | form) on wide windows, a single
    /// stacked column on narrow ones.
    ///
    /// The Fixed card width lives on the OUTER container, but the flex content
    /// (`row!` / `column!`) carries `Length::Fill` so its `Fill` / `FillPortion`
    /// children resolve against a definite width. A `Shrink`-width flex would
    /// compress those children to ~0 intrinsic width (the form fields would
    /// collapse) — see iced's flex layout compression rules.
    fn card<'a>(
        &'a self,
        two_pane: bool,
        avail_width: f32,
        data: &LoginViewData<'a>,
    ) -> Element<'a, LoginMessage> {
        let (content, card_width): (Element<'_, LoginMessage>, f32) = if two_pane {
            // Branding pane (left): logo / wordmark / tagline / version,
            // vertically centered against the taller form via the row's
            // align_y below.
            let branding_pane = column![Self::branding(96.0, 34.0), Self::version_label()]
                .width(Length::FillPortion(4))
                .spacing(18)
                .align_x(Alignment::Center);
            let form_pane = container(self.form_pane(data)).width(Length::FillPortion(5));

            let card_w = (avail_width - 2.0 * LOGIN_PAGE_PAD).min(LOGIN_TWO_PANE_MAX_WIDTH);
            (
                row![branding_pane, form_pane]
                    .width(Length::Fill)
                    .spacing(32)
                    .align_y(Alignment::Center)
                    .boxed(),
                card_w,
            )
        } else {
            let card_w = (avail_width - 2.0 * LOGIN_PAGE_PAD)
                .clamp(LOGIN_CARD_MIN_WIDTH, LOGIN_CARD_MAX_WIDTH);
            (
                column![
                    Self::branding(80.0, 42.0),
                    self.form_pane(data),
                    Self::version_label()
                ]
                .width(Length::Fill)
                .spacing(24)
                .align_x(Alignment::Center)
                .boxed(),
                card_w,
            )
        };

        container(content)
            .padding(36)
            .width(Length::Fixed(card_width))
            .style(|_theme| container::Style {
                background: Some(theme::bg0().into()),
                text_color: Some(theme::fg0()),
                border: iced::Border {
                    color: theme::border(),
                    width: 1.0,
                    radius: theme::ui_radius_md(),
                },
                shadow: iced::Shadow {
                    color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.8),
                    offset: iced::Vector::new(0.0, 10.0),
                    blur_radius: 30.0,
                },
                snap: false,
            })
            .boxed()
    }
}

// ============================================================================
// Saved accounts
// ============================================================================

/// How tall the saved-account list draws: every row up to
/// [`ACCOUNT_ROWS_VISIBLE`], then a capped height that shows half of the
/// next row, so it reads as one that scrolls.
fn accounts_list_height(count: usize) -> f32 {
    let shown = count.min(ACCOUNT_ROWS_VISIBLE) as f32;
    if count > ACCOUNT_ROWS_VISIBLE {
        shown * (ACCOUNT_ROW_HEIGHT + ACCOUNT_ROW_SPACING) + ACCOUNT_ROW_HEIGHT / 2.0
    } else {
        (shown * (ACCOUNT_ROW_HEIGHT + ACCOUNT_ROW_SPACING) - ACCOUNT_ROW_SPACING).max(0.0)
    }
}

/// How much taller the saved-account section makes the card, for the fit
/// heights. Nothing without saved accounts: a first run fits as before.
fn accounts_section_height(count: usize, confirm_open: bool) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let confirm = if confirm_open {
        ACCOUNT_CONFIRM_HEIGHT
    } else {
        0.0
    };
    ACCOUNT_SECTION_CHROME + accounts_list_height(count) + confirm
}

/// `color` at the busy list's alpha when `dim`.
fn dimmed(color: Color, dim: bool) -> Color {
    if dim {
        Color {
            a: color.a * ACCOUNT_BUSY_ALPHA,
            ..color
        }
    } else {
        color
    }
}

/// A row's tag as a small outlined chip, the slot list's title-tag look.
fn account_tag<'a>(tag: &'static str, ink: Color) -> Element<'a, LoginMessage> {
    let edge = Color {
        a: ink.a * ACCOUNT_TAG_EDGE_ALPHA,
        ..ink
    };
    container(
        text(tag)
            .size(11)
            .font(theme::ui_font())
            .color(ink)
            .wrapping(text::Wrapping::None),
    )
    .padding(Padding::ZERO.left(5.0).right(5.0))
    .style(move |_theme| container::Style {
        border: iced::Border {
            color: edge,
            width: 1.0,
            radius: theme::ui_radius_xs(),
        },
        ..Default::default()
    })
    .boxed()
}

/// A row's remove (X) button. Inert, it draws the same glyph with no press
/// handler, so the row keeps its layout.
fn remove_account_button<'a>(account: &SavedAccount, inert: bool) -> Element<'a, LoginMessage> {
    if !inert {
        return modal_icon_button(
            "assets/icons/x.svg",
            MODAL_ICON_SIZE_SMALL,
            LoginMessage::RemoveAccountPressed(account.owner()),
        );
    }
    container(
        embedded_svg::svg_widget("assets/icons/x.svg")
            .width(Length::Fixed(MODAL_ICON_SIZE_SMALL))
            .height(Length::Fixed(MODAL_ICON_SIZE_SMALL))
            .style(|_theme, _status| svg::Style {
                color: Some(dimmed(theme::fg3(), true)),
            }),
    )
    .center(Length::Fixed(MODAL_ICON_BUTTON_SIZE))
    .boxed()
}

/// One of the remove confirm's two buttons: outlined text on the field
/// fill, the `mouse_area(HoverOverlay(container))` chassis. Inert while a
/// login runs.
fn confirm_button<'a>(
    label: &'static str,
    ink: Color,
    edge: Color,
    on_press: LoginMessage,
    inert: bool,
) -> Element<'a, LoginMessage> {
    let body = container(
        text(label)
            .size(13)
            .font(theme::ui_font())
            .color(dimmed(ink, inert)),
    )
    .padding([5, 14])
    .style(move |_theme| container::Style {
        background: Some(theme::bg0_hard().into()),
        border: iced::Border {
            color: dimmed(edge, inert),
            width: 1.0,
            radius: theme::ui_radius_sm(),
        },
        ..Default::default()
    });
    if inert {
        return body.boxed();
    }
    mouse_area(HoverOverlay::new(body).border_radius(theme::ui_radius_sm()))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer)
        .boxed()
}

/// A 1 px rule for the divider between the list and the form.
fn divider_rule<'a>() -> Element<'a, LoginMessage> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_theme| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed()
}

impl LoginPage {
    /// The saved accounts above the form: a heading, one row per account
    /// (scrolling inside a capped height past [`ACCOUNT_ROWS_VISIBLE`]), the
    /// remove confirm when one is open, and a divider into the form. Without
    /// saved accounts it is an empty column, and the card looks the way it
    /// always has.
    fn saved_accounts<'a>(&'a self, data: &LoginViewData<'a>) -> Column<Element<'a, LoginMessage>> {
        if data.accounts.is_empty() {
            return Column::new();
        }
        let busy = self.login_in_progress;

        let rows = Column::with_children(
            data.accounts
                .iter()
                .map(|&entry| self.account_row(entry, busy)),
        )
        .spacing(ACCOUNT_ROW_SPACING)
        .width(Length::Fill);
        let list: Element<'a, LoginMessage> = if data.accounts.len() > ACCOUNT_ROWS_VISIBLE {
            scrollable(rows)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(4.0)
                        .scroller_width(4.0)
                        .spacing(6.0),
                ))
                .width(Length::Fill)
                .height(Length::Fixed(accounts_list_height(data.accounts.len())))
                .style(theme::settings_scrollable_style)
                .boxed()
        } else {
            rows.boxed()
        };

        let mut section = column![
            text("Saved accounts")
                .size(13)
                .font(theme::ui_font())
                .color(theme::fg1()),
            list,
        ]
        .spacing(8)
        .width(Length::Fill);

        // The confirm draws only while its account is on the list (the
        // root closes it once the account leaves).
        if let Some(account) = self.remove_confirm.as_ref().and_then(|owner| {
            data.accounts
                .iter()
                .map(|entry| entry.account)
                .find(|account| account.is(owner))
        }) {
            section = section.push(Self::remove_confirm_panel(account, busy));
        }

        section
            .push(
                row![
                    divider_rule(),
                    text("or log in with a password")
                        .size(12)
                        .font(theme::ui_font())
                        .color(theme::fg3()),
                    divider_rule(),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .boxed(),
            )
            .padding(Padding::ZERO.bottom(16.0))
    }

    /// One saved account: username over server, its tag, a remove button.
    /// Clicking it switches to the account. While a login runs the rows take
    /// no clicks and dim, except the one being connected to, which says so.
    fn account_row<'a>(&self, entry: AccountRow<'a>, busy: bool) -> Element<'a, LoginMessage> {
        let account = entry.account;
        // The form names the account a login, resume or switch is for.
        let connecting = busy && account.owner().is(&self.server_url, &self.username);
        let dim = busy && !connecting;
        let confirming = self
            .remove_confirm
            .as_ref()
            .is_some_and(|owner| account.is(owner));

        let icon = embedded_svg::svg_widget("assets/icons/user-round.svg")
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))
            .style(move |_theme, _status| svg::Style {
                color: Some(dimmed(theme::fg3(), dim)),
            });
        let names = container(
            column![
                text(account.username.as_str())
                    .size(14)
                    .font(theme::ui_font())
                    .color(dimmed(theme::fg0(), dim))
                    .wrapping(text::Wrapping::None)
                    .ellipsis(text::Ellipsis::End),
                text(account.host())
                    .size(12)
                    .font(theme::ui_font())
                    .color(dimmed(theme::fg3(), dim))
                    .wrapping(text::Wrapping::None)
                    .ellipsis(text::Ellipsis::End),
            ]
            .spacing(2),
        )
        .width(Length::Fill)
        .clip(true);

        let mut cells = row![icon, names]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill);
        if connecting {
            cells = cells.push(account_tag(CONNECTING_TAG, theme::accent_bright()));
        } else if let Some(tag) = entry.tag() {
            cells = cells.push(account_tag(tag, dimmed(theme::fg3(), dim)));
        }
        cells = cells.push(remove_account_button(account, busy));

        let edge = if confirming {
            theme::danger()
        } else if connecting {
            theme::accent()
        } else {
            theme::border()
        };
        let card = container(cells)
            .width(Length::Fill)
            .height(Length::Fixed(ACCOUNT_ROW_HEIGHT))
            .padding(Padding::ZERO.left(12.0).right(4.0))
            .align_y(Alignment::Center)
            .style(move |_theme| container::Style {
                background: Some(theme::bg0_hard().into()),
                border: iced::Border {
                    color: dimmed(edge, dim),
                    width: 1.0,
                    radius: theme::ui_radius_sm(),
                },
                ..Default::default()
            });
        if busy {
            return card.boxed();
        }
        mouse_area(HoverOverlay::new(card).border_radius(theme::ui_radius_sm()))
            .on_press(LoginMessage::AccountPressed(account.owner()))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
    }

    /// The inline "remove this account?" under the list: what removing does
    /// (`REMOVE_ACCOUNT_NOTE`, the wording every surface shows), then Cancel
    /// and Remove.
    fn remove_confirm_panel<'a>(account: &SavedAccount, busy: bool) -> Element<'a, LoginMessage> {
        let buttons = row![
            space::horizontal(),
            confirm_button(
                "Cancel",
                theme::fg2(),
                theme::border(),
                LoginMessage::RemoveCancelled,
                busy,
            ),
            confirm_button(
                "Remove",
                theme::danger_bright(),
                theme::danger(),
                LoginMessage::RemoveConfirmed,
                busy,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        container(
            column![
                text(format!("Remove {}?", account.label()))
                    .size(13)
                    .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                    .color(theme::fg0())
                    .width(Length::Fill),
                text(REMOVE_ACCOUNT_NOTE)
                    .size(12)
                    .font(theme::ui_font())
                    .color(theme::fg3())
                    .width(Length::Fill),
                buttons,
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            border: iced::Border {
                color: theme::danger(),
                width: 1.0,
                radius: theme::ui_radius_sm(),
            },
            ..Default::default()
        })
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_wrong_credentials_highlights_both() {
        let err = classify_login_error("Invalid username or password. Please try again.");
        assert_eq!(err.field, Some(LoginField::Credentials));
        assert!(err.highlights(LoginField::Username));
        assert!(err.highlights(LoginField::Password));
        assert!(!err.highlights(LoginField::ServerUrl));
    }

    #[test]
    fn classify_network_blames_server_url() {
        let err = classify_login_error(
            "Network error. Please check your server URL.: error sending request",
        );
        assert_eq!(err.field, Some(LoginField::ServerUrl));
    }

    #[test]
    fn classify_bad_response_blames_server_url() {
        let err = classify_login_error("Invalid server response. Please check your server URL.");
        assert_eq!(err.field, Some(LoginField::ServerUrl));
    }

    #[test]
    fn classify_unknown_preserves_message_without_field() {
        let err = classify_login_error("Authentication failed (Status: 500). Please try again.");
        assert_eq!(err.field, None);
        assert!(err.message.contains("Status: 500"));
    }

    #[test]
    fn double_submit_is_ignored_while_in_progress() {
        let mut page = LoginPage {
            server_url: "http://localhost:4533".into(),
            username: "alice".into(),
            password: "hunter2".into(),
            login_in_progress: true,
            waiting_out_lockout: false,
            error: None,
            remove_confirm: None,
        };
        let (_task, action) = page.update(LoginMessage::LoginPressed);
        assert!(matches!(action, LoginAction::None));
    }

    #[test]
    fn first_press_attempts_login() {
        let mut page = LoginPage {
            server_url: "http://localhost:4533".into(),
            username: "alice".into(),
            password: "hunter2".into(),
            login_in_progress: false,
            waiting_out_lockout: false,
            error: None,
            remove_confirm: None,
        };
        let (_task, action) = page.update(LoginMessage::LoginPressed);
        assert!(matches!(action, LoginAction::AttemptLogin { .. }));
        assert!(page.login_in_progress);
    }

    /// A first run (no saved accounts) fits the window exactly as before the
    /// list existed.
    #[test]
    fn no_saved_accounts_add_no_height() {
        assert_eq!(accounts_section_height(0, false), 0.0);
        assert_eq!(accounts_section_height(0, true), 0.0);
    }

    /// The list grows a row at a time up to the cap, then stays at the cap
    /// (half a row past it, so it reads as one that scrolls).
    #[test]
    fn the_account_list_stops_growing_past_the_cap() {
        assert_eq!(accounts_list_height(1), ACCOUNT_ROW_HEIGHT);
        assert!(accounts_list_height(2) > accounts_list_height(1));
        let capped = accounts_list_height(ACCOUNT_ROWS_VISIBLE + 1);
        assert!(capped > accounts_list_height(ACCOUNT_ROWS_VISIBLE));
        assert_eq!(accounts_list_height(ACCOUNT_ROWS_VISIBLE + 10), capped);
    }

    /// An open remove confirm makes the card taller, so the fit check
    /// scrolls the card sooner rather than clip it.
    #[test]
    fn an_open_confirm_counts_toward_the_fit() {
        assert!(accounts_section_height(2, true) > accounts_section_height(2, false));
    }

    #[test]
    fn empty_field_flags_that_field() {
        let mut page = LoginPage {
            server_url: String::new(),
            username: String::new(),
            password: String::new(),
            login_in_progress: false,
            waiting_out_lockout: false,
            error: None,
            remove_confirm: None,
        };
        let (_task, _action) = page.update(LoginMessage::LoginPressed);
        assert_eq!(
            page.error.as_ref().and_then(|e| e.field),
            Some(LoginField::ServerUrl)
        );
    }
}
