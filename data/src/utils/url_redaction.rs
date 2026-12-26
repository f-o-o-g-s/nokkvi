//! Redact Subsonic credentials (`s=<salt>` / `t=<md5(password+salt)>`, an
//! OpenSubsonic `apiKey=`, a `p=` password, a `jwt=`) from URLs before they
//! reach the log file.
//!
//! Users attach `~/.local/state/nokkvi/nokkvi.log` to bug reports per
//! `CONTRIBUTING.md`. The Subsonic stream URLs we log embed the session's
//! credential: `&s=<salt>&t=<token>`, which together are enough to impersonate
//! the user against the Navidrome API until they rotate their password, or
//! `&apiKey=<key>`, which works until the key is revoked. Anywhere a Subsonic URL
//! crosses into a `tracing` call site, wrap it with `redact_subsonic_url`.
//!
//! The helper preserves the path and every other query parameter (`id=`, `u=`,
//! `f=`, `v=`, `c=`, `_=`, etc.) so logs remain useful for debugging.

use std::borrow::Cow;

/// The query keys that authenticate a Subsonic request on their own (or, for
/// `s` and `t`, as a pair). `u` is the username, not a secret, and stays.
const SECRET_PARAMS: [&str; 5] = ["s", "t", "apiKey", "p", "jwt"];

/// Whether a query key is one of the [`SECRET_PARAMS`]: a URL carrying it
/// carries a credential.
pub(crate) fn is_secret_param(key: &str) -> bool {
    SECRET_PARAMS.contains(&key)
}

/// Strip every [`SECRET_PARAMS`] query parameter (`s`, `t`, `apiKey`, `p`,
/// `jwt`) from a Subsonic URL.
///
/// Returns `Cow::Borrowed` when no redaction is needed (no query string, or
/// no secret params present) and `Cow::Owned` when at least one of the
/// sensitive params was removed.
///
/// # Behavior
/// - Non-URL inputs (no `?`) are returned unchanged.
/// - Param ordering is preserved for the params that remain.
/// - If the secrets are the only params, the trailing `?` is dropped so the
///   result is a clean base URL.
/// - Matching is exact on the key name, case-sensitive, so an `id=...`
///   containing the substring `s=`, or the cover cache buster `_u=`, is not
///   mistakenly stripped.
pub fn redact_subsonic_url(url: &str) -> Cow<'_, str> {
    let Some(query_start) = url.find('?') else {
        return Cow::Borrowed(url);
    };

    let (base, query_with_q) = url.split_at(query_start);
    // query_with_q starts with '?'; skip it for splitting.
    let query = &query_with_q[1..];

    let mut kept: Vec<&str> = Vec::new();
    let mut redacted_any = false;
    for pair in query.split('&') {
        let key = pair.split_once('=').map_or(pair, |(k, _)| k);
        if is_secret_param(key) {
            redacted_any = true;
        } else {
            kept.push(pair);
        }
    }

    if !redacted_any {
        return Cow::Borrowed(url);
    }

    if kept.is_empty() {
        Cow::Owned(base.to_string())
    } else {
        Cow::Owned(format!("{base}?{}", kept.join("&")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_strips_salt_and_token() {
        let url = "http://nav.example.com/rest/stream?id=al-1&u=alice&t=deadbeef&s=cafe&f=json&v=1.8.0&c=nokkvi&_=123";
        let redacted = redact_subsonic_url(url);
        assert_eq!(
            redacted,
            "http://nav.example.com/rest/stream?id=al-1&u=alice&f=json&v=1.8.0&c=nokkvi&_=123"
        );
        // `t=deadbeef` and `s=cafe` are gone; every other param survives.
        assert!(!redacted.contains("t=deadbeef"));
        assert!(!redacted.contains("s=cafe"));
        assert!(redacted.contains("id=al-1"));
        assert!(redacted.contains("u=alice"));
        assert!(redacted.contains("f=json"));
        assert!(redacted.contains("v=1.8.0"));
        assert!(redacted.contains("c=nokkvi"));
        assert!(redacted.contains("_=123"));
    }

    #[test]
    fn no_query_string_unchanged() {
        let url = "http://nav.example.com/rest/stream";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, url);
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    #[test]
    fn non_url_input_unchanged() {
        let input = "not a url at all";
        let redacted = redact_subsonic_url(input);
        assert_eq!(redacted, input);
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    #[test]
    fn only_salt_and_token_strips_question_mark() {
        let url = "http://nav.example.com/rest/stream?t=deadbeef&s=cafe";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, "http://nav.example.com/rest/stream");
    }

    #[test]
    fn only_salt_strips_question_mark() {
        let url = "http://nav.example.com/rest/stream?s=cafe";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, "http://nav.example.com/rest/stream");
    }

    #[test]
    fn params_in_any_order() {
        // s= and t= scattered around other params, not adjacent.
        let url = "http://srv/rest/stream?s=cafe&id=al-1&t=deadbeef&u=alice";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, "http://srv/rest/stream?id=al-1&u=alice");

        // Reverse order.
        let url = "http://srv/rest/stream?u=alice&t=deadbeef&id=al-1&s=cafe";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, "http://srv/rest/stream?u=alice&id=al-1");
    }

    #[test]
    fn no_sensitive_params_borrowed() {
        let url = "http://srv/rest/stream?id=al-1&u=alice&f=json";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, url);
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    #[test]
    fn empty_string_unchanged() {
        let redacted = redact_subsonic_url("");
        assert_eq!(redacted, "");
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    #[test]
    fn longer_keys_containing_s_or_t_not_stripped() {
        // An `id=...` value or a key like `state=` must not be confused with `s=`.
        let url = "http://srv/rest/stream?state=ok&things=cool&id=t=fake";
        let redacted = redact_subsonic_url(url);
        // Nothing was redacted — input returned as-is.
        assert_eq!(redacted, url);
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    #[test]
    fn empty_value_still_redacted() {
        let url = "http://srv/rest/stream?id=al-1&s=&t=";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, "http://srv/rest/stream?id=al-1");
    }

    /// An OpenSubsonic API key logs in on its own, and so does a plain or
    /// `enc:` password, or a Navidrome `jwt`: each is stripped like the
    /// salt/token pair.
    #[test]
    fn api_key_password_and_jwt_are_redacted() {
        let url =
            "http://srv/rest/stream?id=al-1&apiKey=nds_KEYSECRET0123456789abc&f=json&c=nokkvi";
        assert_eq!(
            redact_subsonic_url(url),
            "http://srv/rest/stream?id=al-1&f=json&c=nokkvi"
        );

        let url = "http://srv/rest/ping?u=alice&p=enc:736563726574&v=1.8.0";
        assert_eq!(
            redact_subsonic_url(url),
            "http://srv/rest/ping?u=alice&v=1.8.0"
        );

        let url = "http://srv/rest/getCoverArt?id=al-1&jwt=eyJ.SECRET.sig";
        assert_eq!(
            redact_subsonic_url(url),
            "http://srv/rest/getCoverArt?id=al-1"
        );
    }

    /// Only the exact key names are secrets: `_u=` (the cover cache buster)
    /// and an `apiKeyX=` lookalike stay.
    #[test]
    fn lookalike_keys_are_kept() {
        let url = "http://srv/rest/getCoverArt?id=al-1&_u=2026&apiKeyX=1&pp=2";
        let redacted = redact_subsonic_url(url);
        assert_eq!(redacted, url);
        assert!(matches!(redacted, Cow::Borrowed(_)));
    }

    /// The string helper above only protects URLs we log *directly*. The other
    /// half of the credential surface is `reqwest::Error`, whose `Display`/`Debug`
    /// fold the full failing request URL (including `s=`/`t=`) into their output,
    /// so an error passed on as it came leaks the credential though no URL literal
    /// appears at the call site. The fix everywhere is `reqwest::Error::without_url()`;
    /// this drives one of the app's own paths, a play reported to a server that is
    /// gone (`backend::albums` holds the artwork fetch to the same).
    #[tokio::test]
    async fn a_report_that_reaches_no_server_fails_without_the_credential() {
        // Bind :0 to get an OS-assigned port, then drop the listener so the port is
        // guaranteed closed for this test (avoids a hardcoded ephemeral-range port
        // colliding with a real listener under parallel/CI runs).
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);

        let error = crate::services::api::scrobble::send_scrobble(
            &crate::utils::http::test_client(),
            &format!("http://127.0.0.1:{port}"),
            "u=demo&s=SALT_SECRET&t=TOKEN_SECRET",
            "song1",
            true,
        )
        .await
        .expect_err("a connection to a closed port must fail");

        let logged = format!("{error} {error:?}");
        assert!(!logged.contains("SECRET"), "credential leaked: {logged}");
    }
}
