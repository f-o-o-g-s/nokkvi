//! The starting point for the HTTP clients that talk to the server and the
//! web, so a new client cannot drift from its neighbours by copying one of
//! them. Each site adds what only it needs on top: a redirect policy
//! (`utils::redirects`), a read or total timeout sized for what it fetches, a
//! pool idle time, its own user agent. The audio clients (the decoder and the
//! range reader) keep their own, tighter bounds on a bare [`client_builder`].
//!
//! Every client starts here, the tests' own too: `clippy.toml` refuses
//! reqwest's constructors anywhere else, and a test below looks for its
//! `default()`, which clippy can't name. In a test build ([`TEST_DIRS`]) a
//! client reaches this machine only, so a handler test that runs its work
//! (`crate::test_session` in the UI crate) can't ask LRCLIB, Last.fm or a
//! stranger's server for anything. A live test, run by hand, sets
//! `NOKKVI_LIVE_NETWORK=1`.

use std::{sync::Arc, time::Duration};

use reqwest::{
    Proxy, Url,
    dns::{Addrs, Name, Resolve, Resolving},
};
use url::Host;

use crate::utils::paths::TEST_DIRS;

/// A host that went away fails the connect in this long, not the OS's two
/// minutes of SYN retries, so a loader or a star gets its error instead of
/// hanging.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// TCP keepalive, so a socket that died under a sleep/resume is noticed.
pub const TCP_KEEPALIVE: Duration = Duration::from_secs(30);

/// A client builder with nothing of nokkvi's set yet.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place an async client starts"
)]
pub fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    if this_machine_only() {
        builder
            .proxy(refuse_other_hosts())
            .dns_resolver(Arc::new(ThisMachine))
    } else {
        builder
    }
}

/// [`client_builder`] for a blocking client.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place a blocking client starts"
)]
pub fn blocking_client_builder() -> reqwest::blocking::ClientBuilder {
    let builder = reqwest::blocking::Client::builder();
    if this_machine_only() {
        builder
            .proxy(refuse_other_hosts())
            .dns_resolver(Arc::new(ThisMachine))
    } else {
        builder
    }
}

/// A builder with the user agent, the connect timeout and keepalive. Read
/// timeouts stay per site: a large first page can take the server seconds.
pub fn client_base() -> reqwest::ClientBuilder {
    client_builder()
        .user_agent(crate::USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .tcp_keepalive(TCP_KEEPALIVE)
}

/// A client for a test that needs no more than one.
#[cfg(test)]
pub(crate) fn test_client() -> reqwest::Client {
    client_builder().build().expect("a client")
}

/// Whether this process's clients are kept to this machine: every test build,
/// unless whoever runs it asked for the network.
fn this_machine_only() -> bool {
    TEST_DIRS && std::env::var_os("NOKKVI_LIVE_NETWORK").is_none()
}

/// The name a request to another host is sent to, which [`ThisMachine`]
/// refuses: an address written as numbers is never looked up, so the lookup
/// alone would let it through.
const REFUSED_HOST: &str = "http://not-this-machine.invalid";

const REFUSAL: &str = "a test build only reaches this machine: serve the answer from \
                       127.0.0.1, or run a live test with NOKKVI_LIVE_NETWORK=1";

fn refuse_other_hosts() -> Proxy {
    Proxy::custom(|url| (!is_this_machine(url)).then_some(REFUSED_HOST))
}

fn is_this_machine(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Looks up `localhost` and refuses every other name.
struct ThisMachine;

impl Resolve for ThisMachine {
    fn resolve(&self, name: Name) -> Resolving {
        let found = if name.as_str() == "localhost" {
            // Port 0: the URL's own is put in.
            let here = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
            Ok(Box::new(std::iter::once(here)) as Addrs)
        } else {
            Err(REFUSAL.into())
        };
        Box::pin(std::future::ready(found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::api::test_server::ScriptedServer;

    /// The addresses are ones nobody answers at (kept for documentation), so
    /// even without the guard this asks no real server for anything.
    const ELSEWHERE: [&str; 5] = [
        "http://192.0.2.1/",
        "https://192.0.2.1/",
        "http://[2001:db8::1]/",
        "http://nokkvi-test.invalid/",
        "https://nokkvi-test.invalid/",
    ];

    /// The door `clippy.toml` can't shut: `default()` belongs to a trait, and
    /// clippy finds only a type's own functions. A `Default` that is derived
    /// or inferred names no client, so this can't see one.
    #[test]
    fn no_client_starts_from_its_default() {
        let past_the_funnel = |statement: &str| {
            let named = ["Client::default", "ClientBuilder::default"]
                .iter()
                .flat_map(|name| statement.match_indices(name))
                .any(|(at, _)| !statement[..at].ends_with(|c: char| c.is_alphanumeric()));
            let fallen_back = statement.contains("unwrap_or_default")
                && ["client_builder()", "client_base()"]
                    .iter()
                    .any(|start| statement.contains(start));
            named || fallen_back
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut dirs = ["src", "data/src", "nokkvi-ipc/src"]
            .map(|dir| root.join(dir))
            .to_vec();
        let (mut stray, mut starts) = (Vec::new(), 0);
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("a source dir").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("data/src/utils/http.rs")
                {
                    let text = std::fs::read_to_string(&path).expect("a source file");
                    let code: Vec<_> = text
                        .lines()
                        .filter(|line| !line.trim_start().starts_with("//"))
                        .collect();
                    for statement in code.join("\n").split(';') {
                        starts += usize::from(statement.contains("client_base()"));
                        if past_the_funnel(statement) {
                            stray.push(format!("{}: {}", path.display(), statement.trim()));
                        }
                    }
                }
            }
        }
        assert!(
            starts > 5,
            "the scan found only {starts} clients: it reads too little"
        );
        assert!(
            stray.is_empty(),
            "start these from utils::http::client_builder(): {stray:#?}"
        );
    }

    /// The whole chain of causes, as one line.
    fn told(error: &reqwest::Error) -> String {
        use std::error::Error;
        let mut text = error.to_string();
        let mut cause = error.source();
        while let Some(error) = cause {
            text.push_str(&format!(": {error}"));
            cause = error.source();
        }
        text
    }

    #[tokio::test]
    async fn a_test_builds_client_reaches_this_machine_only() {
        let client = client_builder()
            .connect_timeout(Duration::from_millis(500))
            .build()
            .expect("client");
        for url in ELSEWHERE {
            let error = client.get(url).send().await.expect_err(url);
            assert!(told(&error).contains(REFUSAL), "{url}: {}", told(&error));
        }

        let server = ScriptedServer::start(|_| (200, "{}".to_owned())).await;
        let port = Url::parse(&server.base_url).expect("url").port();
        let named = format!("http://localhost:{}/", port.expect("port"));
        for url in [server.base_url.as_str(), &named] {
            let answer = client.get(url).send().await.expect(url);
            assert!(answer.status().is_success(), "{url}");
        }
    }

    #[test]
    fn a_test_builds_blocking_client_reaches_this_machine_only() {
        let client = blocking_client_builder()
            .connect_timeout(Duration::from_millis(500))
            .build()
            .expect("client");
        for url in ELSEWHERE {
            let error = client.get(url).send().expect_err(url);
            assert!(told(&error).contains(REFUSAL), "{url}: {}", told(&error));
        }
    }

    /// A server here that sends the client on to another host.
    #[tokio::test]
    async fn a_redirect_does_not_lead_off_this_machine() {
        let away = ("Location".to_owned(), ELSEWHERE[0].to_owned());
        let server = ScriptedServer::start_with_headers(vec![away], |_| (307, String::new())).await;
        let error = test_client()
            .get(&server.base_url)
            .send()
            .await
            .expect_err("refused");
        assert!(told(&error).contains(REFUSAL), "{}", told(&error));
    }
}
