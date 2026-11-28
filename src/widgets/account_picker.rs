//! Account switcher: the saved accounts in a picker modal, opened from the
//! hamburger's "Switch Account…" entry.
//!
//! The list state and modal chrome are the shared picker shell
//! (`widgets::picker_modal`). A row is a saved account (username, server
//! host, and the tag every surface gives it, `AccountRow::tag`), and the last
//! row adds one. Choosing a row hands the account to `update/accounts.rs`,
//! which owns switching; the X on a row asks before removing it.
//!
//! State lives on `Nokkvi.accounts.picker`; the handler is
//! `update/account_picker.rs`.

use iced::{
    Alignment, Border, Element, Length, Widget as _,
    font::Weight,
    widget::{Space, column, container, mouse_area, row, svg, text},
};
use nokkvi_data::{accounts::SavedAccount, credentials::SessionOwner};

use crate::{
    app_message::AccountsMessage,
    embedded_svg,
    state::{AccountRow, AccountsState},
    theme,
    widgets::{
        modal_button::modal_icon_button,
        picker_modal::{PickerChrome, PickerList, picker_modal},
        sizes::{MODAL_ICON_BUTTON_SIZE, MODAL_ICON_SIZE_SMALL},
    },
};

/// `text_input` ID for the switcher's search field, focused on open.
pub(crate) const ACCOUNT_PICKER_SEARCH_INPUT_ID: &str = "account_picker_search";

/// The label of the row that adds an account.
pub(crate) const ADD_ACCOUNT_LABEL: &str = "Add account…";

/// One row of the switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountEntry {
    /// A saved account, by the identity storage keys it under. What the row
    /// shows is read from `AccountsState::rows()` when it is drawn, so the
    /// tag always matches the login screen's and the CLI's.
    Account(SessionOwner),
    /// The last row: log in to an account that is not saved yet.
    AddAccount,
}

/// State for the account switcher overlay.
#[derive(Debug, Clone)]
pub struct AccountPickerState {
    pub(crate) list: PickerList<AccountEntry>,
}

impl AccountPickerState {
    /// Every saved account in list order, then the add row, centered on the
    /// account in use.
    pub(crate) fn new(accounts: &AccountsState) -> Self {
        let mut list = PickerList::new(entries(accounts));
        if let Some(current) = accounts.rows().find(|row| row.current) {
            list.center_on(&AccountEntry::Account(current.account.owner()));
        }
        Self { list }
    }

    /// Recompute the rows against the search query: an account passes when
    /// its username or server host contains it, any case. The add row always
    /// stays.
    pub(crate) fn refilter(&mut self, accounts: &[SavedAccount]) {
        self.list
            .refilter(|entry, query| keeps(entry, query, accounts));
    }

    /// This switcher over the saved accounts as they are now (after a
    /// removal or any other reload of the list), keeping the search and the
    /// centered row. A centered row that is gone leaves its place to the row
    /// that took it.
    pub(crate) fn rebuilt(self, accounts: &AccountsState) -> Self {
        let centered = self.list.centered().cloned();
        let centered_index = self
            .list
            .slot_list
            .get_effective_center_index(self.list.filtered.len());

        let mut list = PickerList::new(entries(accounts));
        list.search_query = self.list.search_query;
        let mut state = Self { list };
        state.refilter(&accounts.list);

        match centered {
            Some(entry) if state.list.filtered.contains(&entry) => state.list.center_on(&entry),
            _ => {
                if let Some(index) = centered_index {
                    let last = state.list.filtered.len().saturating_sub(1);
                    state.list.set_offset(index.min(last));
                }
            }
        }
        state
    }
}

/// The switcher's rows: `rows()` in list order, then the add row.
fn entries(accounts: &AccountsState) -> Vec<AccountEntry> {
    accounts
        .rows()
        .map(|row| AccountEntry::Account(row.account.owner()))
        .chain(std::iter::once(AccountEntry::AddAccount))
        .collect()
}

/// Whether `entry` passes the lowercased search `query`.
fn keeps(entry: &AccountEntry, query: &str, accounts: &[SavedAccount]) -> bool {
    match entry {
        AccountEntry::AddAccount => true,
        AccountEntry::Account(owner) => accounts
            .iter()
            .find(|account| account.is(owner))
            .is_some_and(|account| {
                query.is_empty()
                    || account.username.to_lowercase().contains(query)
                    || account.host().to_lowercase().contains(query)
            }),
    }
}

/// What choosing `entry` asks of the saved accounts: a switch to the
/// account, or adding one. The account in use asks nothing (choosing it only
/// closes the switcher).
pub(crate) fn chosen_message(
    entry: &AccountEntry,
    accounts: &AccountsState,
) -> Option<AccountsMessage> {
    match entry {
        AccountEntry::AddAccount => Some(AccountsMessage::AddAccount),
        AccountEntry::Account(owner) => {
            let in_use = accounts
                .find(owner)
                .is_some_and(|account| accounts.is_active(account));
            (!in_use).then(|| AccountsMessage::Switch(owner.clone()))
        }
    }
}

/// Switcher messages.
#[derive(Debug, Clone)]
pub enum AccountPickerMessage {
    /// Open the switcher (the hamburger's "Switch Account…").
    Open,
    /// Close without choosing (Escape, backdrop click, X).
    Close,
    /// Search input changed.
    SearchChanged(String),
    /// Slot navigation.
    SlotListUp,
    SlotListDown,
    SlotListSetOffset(usize),
    /// Click on a row of the filtered list.
    ClickItem(usize),
    /// Choose the centered row (Enter).
    ActivateCenter,
    /// A row's X: ask before removing that account.
    AskRemove(SessionOwner),
}

/// Render the switcher, meant to be stacked on top of the app.
pub(crate) fn account_picker_overlay<'a>(
    state: &'a AccountPickerState,
    accounts: &'a AccountsState,
    window_height: f32,
) -> Element<'a, AccountPickerMessage> {
    picker_modal(
        PickerChrome {
            title: "Switch Account",
            after_title: None,
            before_close: None,
            search_placeholder: "Type to filter accounts...",
            search_input_id: ACCOUNT_PICKER_SEARCH_INPUT_ID,
            on_search: AccountPickerMessage::SearchChanged,
            on_close: AccountPickerMessage::Close,
            on_up: AccountPickerMessage::SlotListUp,
            on_down: AccountPickerMessage::SlotListDown,
            on_set_offset: AccountPickerMessage::SlotListSetOffset,
            // Never shown: the add row passes every search.
            empty_text: "No accounts match the search query",
            window_height,
        },
        &state.list,
        move |entry, ctx| {
            let row = match entry {
                AccountEntry::Account(owner) => {
                    match accounts.rows().find(|row| row.account.is(owner)) {
                        Some(row) => Some(row),
                        // Not listed: never drawn, since every reload of the
                        // list rebuilds these rows with it.
                        None => return Space::new().boxed(),
                    }
                }
                AccountEntry::AddAccount => None,
            };
            render_row(row, ctx.item_index, ctx.is_center, ctx.row_height)
        },
    )
}

/// One row: a saved account (`Some`) or the add row (`None`).
fn render_row<'a>(
    account: Option<AccountRow<'_>>,
    item_index: usize,
    is_center: bool,
    row_height: f32,
) -> Element<'a, AccountPickerMessage> {
    let current = account.is_some_and(|row| row.current);
    let label_color = if current && !is_center {
        // The active entry's accent, as the MilkDrop picker marks the preset
        // on screen.
        theme::accent()
    } else if is_center {
        theme::fg0()
    } else {
        theme::fg2()
    };
    let subtitle_color = if is_center {
        theme::fg2()
    } else {
        theme::fg3()
    };
    let weight = if is_center {
        Weight::Bold
    } else {
        Weight::Medium
    };

    let (icon, title, subtitle) = match account {
        Some(row) => {
            let host = row.account.host();
            let subtitle = match row.tag() {
                Some(tag) => format!("{host} · {tag}"),
                None => host,
            };
            (
                "assets/icons/user-round.svg",
                row.account.username.clone(),
                subtitle,
            )
        }
        None => (
            "assets/icons/plus.svg",
            ADD_ACCOUNT_LABEL.to_owned(),
            "Log in to another server or user".to_owned(),
        ),
    };

    // The default-playlist picker's placeholder thumbnail: a square chip
    // sized off the row, the glyph at half its size.
    let chip_size = (row_height - 16.0).max(32.0);
    let icon_color = if current { label_color } else { subtitle_color };
    let chip = container(
        embedded_svg::svg_widget(icon)
            .width(Length::Fixed(chip_size * 0.5))
            .height(Length::Fixed(chip_size * 0.5))
            .style(move |_theme, _status| svg::Style {
                color: Some(icon_color),
            }),
    )
    .width(Length::Fixed(chip_size))
    .height(Length::Fixed(chip_size))
    .center(Length::Fixed(chip_size))
    .style(|_theme: &iced::Theme| container::Style {
        background: Some(theme::bg2().into()),
        border: Border {
            radius: theme::ui_radius_sm(),
            ..Default::default()
        },
        ..Default::default()
    });

    let text_col = column![
        text(title)
            .size(14.0)
            .font(theme::weighted_ui_font(weight))
            .color(label_color)
            .wrapping(iced::widget::text::Wrapping::None),
        text(subtitle)
            .size(11.0)
            .font(theme::ui_font())
            .color(subtitle_color)
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(2);

    // Every account but the one in use can be removed. The current row keeps
    // the X's width, so the text column ends at the same place on every row.
    let remove: Element<'a, AccountPickerMessage> = match account {
        Some(row) if !row.current => modal_icon_button(
            "assets/icons/x.svg",
            MODAL_ICON_SIZE_SMALL,
            AccountPickerMessage::AskRemove(row.account.owner()),
        ),
        Some(_) | None => Space::new()
            .width(Length::Fixed(MODAL_ICON_BUTTON_SIZE))
            .boxed(),
    };

    let body = container(
        row![
            Space::new().width(Length::Fixed(12.0)),
            chip,
            Space::new().width(Length::Fixed(12.0)),
            container(text_col).width(Length::Fill).clip(true),
            Space::new().width(Length::Fixed(8.0)),
            remove,
            Space::new().width(Length::Fixed(8.0)),
        ]
        .align_y(Alignment::Center)
        .height(Length::Fill),
    )
    .height(Length::Fixed(row_height))
    .width(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: is_center.then(|| theme::bg1().into()),
        border: Border {
            radius: theme::ui_radius_sm(),
            ..Default::default()
        },
        ..Default::default()
    });

    // The X is a mouse_area of its own, so its press is captured before
    // this row's (which chooses the row).
    mouse_area(body)
        .on_press(AccountPickerMessage::ClickItem(item_index))
        .interaction(iced::mouse::Interaction::Pointer)
        .boxed()
}

#[cfg(test)]
mod tests {
    use nokkvi_data::accounts::SavedSessionState;

    use super::*;

    const LOCAL: &str = "http://localhost:4533";
    const DEMO: &str = "https://demo.navidrome.org";

    fn account(server_url: &str, username: &str) -> SavedAccount {
        SavedAccount {
            server_url: server_url.to_owned(),
            username: username.to_owned(),
            session: SavedSessionState::Until(i64::MAX),
        }
    }

    fn accounts(list: Vec<SavedAccount>, active: Option<&SavedAccount>) -> AccountsState {
        AccountsState {
            list,
            active: active.map(SavedAccount::owner),
            ..Default::default()
        }
    }

    #[test]
    fn with_no_account_in_use_it_opens_on_the_first_row() {
        let state = AccountPickerState::new(&accounts(
            vec![account(LOCAL, "foogs"), account(DEMO, "demo")],
            None,
        ));
        assert_eq!(
            state.list.centered(),
            Some(&AccountEntry::Account(account(LOCAL, "foogs").owner()))
        );
    }

    #[test]
    fn with_no_saved_account_only_the_add_row_shows() {
        let state = AccountPickerState::new(&AccountsState::default());
        assert_eq!(state.list.filtered, [AccountEntry::AddAccount]);
    }

    #[test]
    fn choosing_maps_each_row_to_what_it_asks() {
        let foogs = account(LOCAL, "foogs");
        let demo = account(DEMO, "demo");
        let state = accounts(vec![foogs.clone(), demo.clone()], Some(&foogs));

        assert!(matches!(
            chosen_message(&AccountEntry::AddAccount, &state),
            Some(AccountsMessage::AddAccount)
        ));
        assert!(
            chosen_message(&AccountEntry::Account(foogs.owner()), &state).is_none(),
            "the account in use only closes the switcher"
        );
        assert!(matches!(
            chosen_message(&AccountEntry::Account(demo.owner()), &state),
            Some(AccountsMessage::Switch(owner)) if owner == demo.owner()
        ));
    }

    /// An account that left the list since the row was drawn still asks for
    /// the switch, which says it is no longer saved.
    #[test]
    fn choosing_an_account_no_longer_listed_still_asks_for_it() {
        let gone = account(DEMO, "demo");
        let state = accounts(vec![account(LOCAL, "foogs")], None);
        assert!(matches!(
            chosen_message(&AccountEntry::Account(gone.owner()), &state),
            Some(AccountsMessage::Switch(_))
        ));
    }

    /// The centered row is removed: the row that slides into its place is
    /// centered, not the top of the list.
    #[test]
    fn a_rebuild_without_the_centered_row_keeps_its_place() {
        let foogs = account(LOCAL, "foogs");
        let alice = account(LOCAL, "alice");
        let demo = account(DEMO, "demo");
        let before = accounts(vec![foogs.clone(), alice.clone(), demo.clone()], None);
        let mut state = AccountPickerState::new(&before);
        state.list.center_on(&AccountEntry::Account(alice.owner()));

        let after = accounts(vec![foogs, demo.clone()], None);
        let state = state.rebuilt(&after);

        assert_eq!(
            state.list.centered(),
            Some(&AccountEntry::Account(demo.owner()))
        );
    }
}
