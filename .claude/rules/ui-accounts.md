---
paths:
  - "src/update/{accounts,account_picker}.rs"
  - "src/state/accounts.rs"
  - "src/views/login.rs"
  - "src/widgets/account_picker.rs"
  - "src/update/tests/{accounts,account_picker,login_accounts}.rs"
---

# Saved Accounts (UI)

The store is `nokkvi_data::accounts` (CLAUDE.md); messages are `Message::Accounts(AccountsMessage)`, state `Nokkvi.accounts: AccountsState`. How one session gives way to the next: gotchas/async-state.md.

- **`Switch(owner)`**: nothing for the account in use; ignored while `login_page.login_in_progress` (one login, resume or switch at a time); else `reset_session_state(SessionEnd::Parked)` when a session runs, the form prefilled with the target, and either the chained `ResumeSaved(owner)` → `start_resume(ResumeSource::Saved)` (`update/navigation.rs`: the saved session is read from storage when the resume runs, then goes through the same `finish_login(Resume)` a launch does, so the session check and the lockout rule hold) or, for an account that needs its password, the login form with the password focused. `login_in_progress` is set at the switch, not when the resume starts, so nothing can be submitted while the old session is being parked.
- `AddAccount` parks the running session and empties the form; `Remove(owner)` refuses the account in use; `Loaded(list)` replaces the list, re-reads the clock (`AccountsState::refresh_clock`: a view never reads it, so "password needed" is judged in `update`), closes the login screen's remove confirm for an account that left and rebuilds an open switcher.
- **One list, one wording**: every surface that lists accounts draws from `AccountsState::rows()` (`AccountRow`, `tag()`) and takes its words from `PASSWORD_NEEDED_TAG` / `CURRENT_ACCOUNT_TAG` / `REMOVE_ACCOUNT_NOTE` (`src/state/accounts.rs`): the login screen's list (`views/login.rs`, sized by `fit_card` so a long list never pushes the form off screen), the account switcher and the `accounts` CLI verb. Account writes go through the launch's storage handle (`account_storage`), never a session's.
- **Account Switcher** (`widgets/account_picker.rs`, `update/account_picker.rs`; state `Nokkvi.accounts.picker`): a root modal (ui-window.md) opened by the hamburger's Switch Account… and Shift+U (Theater Passthrough), never on the login screen, which lists the accounts itself. Rows are `rows()` in list order (the account in use centred at open, in the accent) plus a last `Add account…` row that every search keeps. Enter or a click closes the modal first, then hands `Switch` / `AddAccount` to `handle_accounts` (the account in use only closes). A row's X (never on the account in use) opens the text-input dialog's confirm (`open_remove_account_confirmation`, the red Remove); confirming sends `Remove` and the switcher stays open, rebuilt by the `Loaded` that follows (`rebuild_account_picker`, keeping the search and the centred row).
