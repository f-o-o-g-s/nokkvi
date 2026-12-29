---
paths:
  - "src/update/{ipc,needs,mpris,tray}.rs"
  - "src/update/tests/{ipc,command_needs}.rs"
---

# Gotchas: CLI Verbs and Commands

The launch lock's rules are its module docs (`nokkvi_ipc::instance_lock`) and `second_launch_action` in `src/main.rs`.

- **Every command names what it needs, checked once** (`update/needs.rs`, `Nokkvi::unmet`): each `define_commands!` row carries a required `needs none | session | window` token the macro checks before the body; `MprisEvent::needs()` / `TrayEvent::needs()` are exhaustive and checked first in `handle_mpris` / `handle_tray`; every key needs a session (the login guard). Logged out, `shell_task` drops the work, so a verb that went ahead would claim success. `update/tests/command_needs.rs` drives every verb logged out.
- **The account verbs go through the UI's handler**: `nokkvi accounts` reads `AccountsState::rows()` and `nokkvi switch-account <user@server>` calls `handle_accounts(AccountsMessage::Switch)` on the login and home screens alike, so the verb skips nothing a click does (session check, busy rule, teardown). Its reply names what was started (`resuming` / `password-needed` / `current`); the outcome is read afterwards with `accounts`. The name splits at the LAST `@` (`nokkvi_data::accounts::find`), since a username can hold one. A switch from a window closed to the tray brings the window back only when it ends at the login form (`show_hidden_login_form`: password needed, or the resume failed); one that resumes leaves it closed.
- **`queue-push` / `queue-pull`** check `supports_index_based_queue()` and that no radio plays through `guard_queue_sync` (ui-queue.md "Queue Server Sync").
