---
paths:
  - "data/src/services/api/**"
  - "data/src/services/{auth,api_key}.rs"
  - "data/src/services/radio_scrobble/**"
  - "data/src/{accounts,credentials}.rs"
  - "data/src/backend/{auth,app_service,albums}.rs"
  - "data/src/utils/{redirects,url_redaction,artwork_url}.rs"
  - "data/src/audio/{decoder,range_http_reader,engine}.rs"
  - "src/services/navidrome_sse.rs"
  - "src/update/{navigation,accounts}.rs"
---

# Gotchas: Credentials and Sessions

- **The Subsonic credential is opaque**: it is the token pair (`u=…&s=…&t=…`) or an API key (`apiKey=…`, `services/api_key.rs`). Never read the username out of it (use `AuthGateway::username()` or the stored `SessionOwner`); never add `u`/`p`/`t`/`s`/`jwt` to a `/rest` request (beside a key the server answers error 43, and Navidrome merges a form body into the query before it checks); send any URL that carries it to a log through `redact_subsonic_url`, and turn a `reqwest::Error` from such a request into text only after `without_url()` (its message embeds the URL; `send_scrobble` is the pattern). Read a credential through `CredentialParts::parse` (`services/auth.rs`, beside the builder `subsonic_token_credential`: form-decoded salt, token and apiKey, with no username field on purpose). Usernames compare with `same_user` and key with `user_key` (case-insensitive, as Navidrome's `COLLATE NOCASE` lookup), never an inline `to_lowercase`.
- **A session write names the account it is for** (`data/src/accounts.rs`): several accounts have a saved session, and a session's own writers (the refreshed JWT, the API-key upgrade) can still be in flight when the user switches to another. Every write runs in one `StateStorage::transact` and checks the owner there: `save_refreshed_jwt` / `save_upgraded_credential` land in that owner's live session, its parked session, or nowhere (`SessionWrite`), and `end_session` clears that owner's tokens only (a refused resume after a switch leaves the account the user came from parked). A new piece of saved session state gets an owner-checked writer there; the live keys (`jwt_token`, `subsonic_credential`, `session_owner`) are written nowhere else.
- **Nothing sends the credential before the session check**: Navidrome 0.64.1+ locks a user out from one address after 5 failed `/rest` logins in 20 s and then answers every request, the correct password too, with the same error 40 (`auth_limiter.go`). So `finish_login` (`update/navigation.rs`) checks the session before `LoginSuccess` lets the home screen's first burst out, and a new request on the resume or login path goes after the check.
  - A resume asks the native keepalive (`AuthGateway::check_token`, outside the limiter), then one strict ping (`check_credential`) when the keepalive accepted or gave no verdict (`SessionCheck::Unknown`: a proxy's or the server's error page). A refusal ends the saved session on the login form, keeping a password typed meanwhile (`LoginPage::on_session_ended`). No answer at all (`SessionCheck::Unreachable`: a transport failure, the 5 s timeout) resumes unchecked without a ping, so a server that is down costs one timeout, not two; a ping without a verdict goes ahead unchecked too.
  - A password login pings after its key step, reads an error 40 there as the lockout, tells the form (`LoginProgress`) and waits it out (`wait_out_lockout`).
  - An account switch (`update/accounts.rs`) resumes through the same `finish_login(Resume)`, so each switch costs one keepalive and one ping with a credential the server last accepted, and a refusal ends only that account's saved session. An account whose saved JWT is past its own `exp` is never tried (`SavedAccount::needs_password`: the login form, filled in).
- **A client that sends a credential sets a redirect policy** (`utils::redirects`): reqwest's default follows a 307/308 to any host, sending the body (a `/rest` form, the login's password, a new API key) and custom headers like `X-ND-Authorization` again. Use `server_only()` for a client whose every request carries one (API client, login, SSE, covers, radio scrobbles to Last.fm and ListenBrainz) and `guard_credential_urls()` for one that also fetches other hosts (the audio decoder and range reader play stations, which redirect freely). A refused hop comes back as the 3xx answer.
