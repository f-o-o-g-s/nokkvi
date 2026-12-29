---
paths:
  - "data/src/services/{state_storage,storage_keys,unreadable,api_key,radio_art_store}.rs"
  - "data/src/{accounts,credentials}.rs"
  - "data/src/backend/auth.rs"
  - "data/src/services/api/{players,transcodings}.rs"
  - "data/src/types/{player_override,saved_names}.rs"
  - "data/src/services/testdata/{saved_names.toml,user_settings.golden.json}"
---

# Backend: Persistence, Sessions and Credentials

config.toml and the theme files: backend-settings.md. The queue's blobs and their per-session slots: backend-queue.md.

## redb (`app.redb`, `services/state_storage.rs`)

- Generic key/value: `save` / `load` (JSON), `save_binary` / `load_binary` (bincode), `load_raw` / `write_batch` to move blobs between keys in one transaction, `transact(|txn| …)` for a read-then-write that must not go stale (redb runs one write transaction at a time).
- **A session's handle retires** (one open handle per run: CLAUDE.md): `reset_session_state` calls `retire()` on the session's `session_view()` as its last step, after which every write through it fails. The queue and the settings are whole blobs under fixed keys, so a save from a task that outlived its session (an iced task holding the old backend, which the TaskManager drain cannot reach) would otherwise land under the next account's keys. Anything that writes after its session ended takes its own `session_view()` (the logout's key revoke) or the launch's handle (the saved accounts).
- **A blob that can't be read is copied before anything is saved over it** (`services/unreadable.rs`: `set_aside`, one write that also stores the sentence the next login that stands toasts, `LoginSuccess::unreadable`; the queue per owner, `slots::set_aside_unreadable`, whose "Playing From" playlist is cleared with it, `QueueManager::started_unreadable`). A copy that fails leaves the original alone. `user_settings` is then read value by value (`readable_part`), because a newer nokkvi's mode, sort or hotkey name fails the whole blob, and the volume and default playlist live nowhere else.

## Frozen names

A round trip reads with the table it wrote with, so it can't see a renamed word. These are held against literal copies, and the one that fails says what to do:

- **The words users save** (`testdata/saved_names.toml`, read by `types/saved_names.rs`): each line is `saved_word = "RustVariant"`. A new item adds its line. A Rust variant renamed on its own changes the right-hand side. A changed word keeps the old line, teaches the reader the old word, and adds a line for the new one. Rule operators are Navidrome's words, so they change only when the server's do.
- **The names inside app.redb**: its table and encodings (`the_file_keeps_its_table_and_its_encodings`), the keys and the separator (`storage_keys.rs`'s tests), the account records (`the_saved_account_records_of_an_older_app_redb_still_read`) and the `user_settings` blob (`a_saved_blob_keeps_its_sorts_and_hotkeys`). Every app.redb out there has the old name, so write the migration that reads it first, keep the old bytes in the test, and pin the new name beside them. A field that is only added goes into the golden copy, with a serde default for the files that lack it.

## Sessions and credentials (`credentials.rs`, `accounts.rs`)

- `server_url` / `username` in config.toml name the account in use (written only by a successful login). Sessions live in redb: the saved-account list in added order (seeded on first read from the live session's owner and the owners of parked queues), the **live session** under the three keys nokkvi always used (JWT + Subsonic credential + `SessionOwner`, so a hand-edited config.toml and an older build read them as before), and a **parked session** per other account, keyed like `QueueOwner`. The credential is the `/auth/login` token pair or an API key (gotchas/credentials.md "The Subsonic credential is opaque").
- Every session write names its owner and runs in one `transact` (gotchas/credentials.md "A session write names the account it is for"): `activate_session` (a login or resume that passed its checks, from `finish_login` before `LoginSuccess`; another owner's live session is parked, not overwritten), `park_session` (a switch away), `end_session` (logout, expiry, a refused resume: that owner's tokens only; the account stays listed), `remove`, and the late writers `save_refreshed_jwt` / `save_upgraded_credential`. The JWT-refresh callback is installed after `activate_session`, so a login that fails leaves nothing on disk.
- A launch resumes the live session only while config.toml names its owner (`resume_identity`; a config.toml without the pair resumes as the owner; a stored but unreadable owner never resumes), else the parked session of the account config.toml names (`accounts::startup`).
- **No password on disk**: the JWT auto-refreshes via `X-ND-Authorization`; a resume checks the saved session before the home screen (gotchas/credentials.md "Nothing sends the credential before the session check"), so an expired JWT (48 h default) or a changed password lands on the login screen. A saved account whose JWT is past its own `exp` reads "password needed" up front (`SavedAccount::needs_password`).

## OpenSubsonic API keys

`services/api_key.rs` (module docs: the key, the player it lives on, one player per install and owner) and `AuthGateway::establish_api_key` / `revoke_api_key`; the cases are pinned by `backend/auth.rs`'s tests.

- When `getOpenSubsonicExtensions` lists `apiKeyAuthentication`, every password login mints a fresh key (`ApiKey::mint`), puts it on nokkvi's player with a key-only `PUT /api/player/{id}` (the player's id and user id kept in redb under `api_key_players`), confirms it with `tokenInfo`, then swaps the session's `/rest` credential to `apiKey=<key>`. A 404 makes a new player (`POST /api/player`, seeded from the player Navidrome registered for nokkvi's token requests; `scrobbleEnabled` is always sent, because an omitted field is Go's zero value).
- Nothing is written before every check passes: a 403, an unreadable player list or record, or a JWT whose `sub` isn't (or can't be read as) the session's user fails the setup first; a player it can't record fails it after. Every failure, and a server without the extension, keeps the token pair; only a login whose server sent no token pair and could not get a key fails.
- A resumed token session upgrades in the tracked `api_key_upgrade` task and saves only the credential (`accounts::save_upgraded_credential`, owner-checked, never rolling back the JWT). A resumed keyed session on a server whose extension list lacks the key extension ends (`extensions_fetched_message`).
- An explicit logout revokes the key (key-only PUT, empty value) after reading the player (a revoke is owner-or-admin, so another user's row is never touched), on a client that never persists a refreshed JWT, under the process-wide key-write lock claimed synchronously in `handle_settings_logout` and bounded by `KEY_REVOKE_BUDGET`; a failure toasts, and so does a keyed session whose player has no record. An expired session keeps its key until the next login replaces it; an account switch (which parks the session) keeps it for the switch back.

## nokkvi's own player row (read only)

`AuthGateway::own_player`, `AppService::server_player_override` → `types::player_override::PlayerOverride`: the row whose transcoding and max bit rate the server applies to every stream nokkvi plays (measured: a forced transcoding replaces nokkvi's format AND bit rate; a max bit rate alone transcodes every song above it, even under Original). A keyed session plays as the player its key is on (the redb record; gone or unrecorded → none); a token session as the player Navidrome registered for nokkvi's requests (`api_key::token_player`: client `nokkvi`, no key, the user's, most recently seen). A forced transcoding's own row (`services/api/transcodings.rs`, readable by any user) names its format. Settings shows it under Streaming Quality (settings-view.md); nokkvi never writes either row.

## RadioArtStore

`services/radio_art_store.rs`: a bounded (entry-count + total-bytes LRU), server-URL-namespaced bincode blob in the shared redb (key `RADIO_ART_INDEX`) that remembers logo-less stations' last ICY now-playing art. A station with an admin `coverArt` logo is never stored.
