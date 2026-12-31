//! A scripted local HTTP server for tests that make several requests in a
//! row (the one-request helper is `subsonic::tests::one_shot_server`). The
//! UI crate's tests start one too (`crate::test_session` there), so it is
//! compiled for them as well: the `hermetic-test-dirs` feature, never on in a
//! release build.
//!
//! Every request is recorded and answered by the test's handler, one
//! connection per request (`Connection: close`).

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use parking_lot::Mutex;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// One request the server saw.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    /// The path without the query string.
    pub path: String,
    pub query: String,
    /// Header names lowercased, in order.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Recorded {
    /// A form or query parameter's value: the body's first (a form POST),
    /// else the query's.
    pub fn param(&self, name: &str) -> Option<String> {
        url::form_urlencoded::parse(self.body.as_bytes())
            .chain(url::form_urlencoded::parse(self.query.as_bytes()))
            .find_map(|(key, value)| (key == name).then(|| value.into_owned()))
    }

    /// A form parameter from the body only: a credential nokkvi POSTs must
    /// stay out of the URL, where server access logs keep it.
    pub fn form(&self, name: &str) -> Option<String> {
        url::form_urlencoded::parse(self.body.as_bytes())
            .find_map(|(key, value)| (key == name).then(|| value.into_owned()))
    }

    /// A header's value, by case-insensitive name.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find_map(|(key, value)| (*key == name).then_some(value.as_str()))
    }

    /// The body as JSON (a native-API request).
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }

    pub fn is(&self, method: &str, path: &str) -> bool {
        self.method == method && self.path == path
    }
}

/// A status that is no status: the request gets no answer, and its connection
/// stays open.
pub const NO_ANSWER: u16 = 0;

type Handler = dyn Fn(&Recorded) -> (u16, String) + Send + Sync;

pub struct ScriptedServer {
    pub base_url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    /// Most requests read and not yet answered at one time
    /// ([`Self::start_concurrent`]; always at most 1 otherwise).
    max_in_flight: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ScriptedServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl ScriptedServer {
    /// Start a server on an ephemeral local port that answers each request
    /// with `handler`'s `(status, JSON body)`.
    pub async fn start(
        handler: impl Fn(&Recorded) -> (u16, String) + Send + Sync + 'static,
    ) -> Self {
        Self::start_with_headers(Vec::new(), handler).await
    }

    /// [`Self::start`], adding `headers` to every response (Navidrome's
    /// `X-ND-Authorization` refreshed token, say).
    pub async fn start_with_headers(
        headers: Vec<(String, String)>,
        handler: impl Fn(&Recorded) -> (u16, String) + Send + Sync + 'static,
    ) -> Self {
        let extra: String = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let base_url = format!("http://{}", listener.local_addr().expect("local addr"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let seen = requests.clone();
        let task = tokio::spawn(async move {
            let mut unanswered = Vec::new();
            while let Ok((mut socket, _)) = listener.accept().await {
                let Some(request) = read_request(&mut socket).await else {
                    continue;
                };
                let (status, body) = handler(&request);
                seen.lock().push(request);
                if status == NO_ANSWER {
                    unanswered.push(socket);
                    continue;
                }
                let response = format!(
                    "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\n{extra}\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    reason(status),
                    body.len()
                );
                answer(&mut socket, &response).await;
            }
        });
        Self {
            base_url,
            requests,
            max_in_flight: Arc::new(AtomicUsize::new(1)),
            task,
        }
    }

    /// A server that answers each connection on its own task, `delay_for`
    /// the request after reading it, so requests sent together overlap;
    /// [`Self::max_in_flight`] says how many did at most. Requests are
    /// recorded in the order they arrive. Real sockets and a real sleep: its
    /// test runs on the real clock.
    pub async fn start_concurrent(
        delay_for: impl Fn(&Recorded) -> Duration + Send + Sync + 'static,
        handler: impl Fn(&Recorded) -> (u16, String) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let base_url = format!("http://{}", listener.local_addr().expect("local addr"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let delay_for: Arc<dyn Fn(&Recorded) -> Duration + Send + Sync> = Arc::new(delay_for);
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let (seen, most) = (requests.clone(), max_in_flight.clone());
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (handler, delay_for) = (handler.clone(), delay_for.clone());
                let (seen, in_flight, most) = (seen.clone(), in_flight.clone(), most.clone());
                tokio::spawn(async move {
                    let Some(request) = read_request(&mut socket).await else {
                        return;
                    };
                    let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    let (status, body) = handler(&request);
                    let delay = delay_for(&request);
                    seen.lock().push(request);
                    tokio::time::sleep(delay).await;
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    let response = format!(
                        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        reason(status),
                        body.len()
                    );
                    answer(&mut socket, &response).await;
                });
            }
        });
        Self {
            base_url,
            requests,
            max_in_flight,
            task,
        }
    }

    /// Every request so far, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().clone()
    }

    /// Most requests the server held at once.
    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::SeqCst)
    }
}

/// Send `response` and close. A client that hung up first is no failure: a
/// test often drops what it asked for.
async fn answer(socket: &mut tokio::net::TcpStream, response: &str) {
    if socket.write_all(response.as_bytes()).await.is_err() || socket.shutdown().await.is_err() {
        tracing::debug!("The client hung up before its answer was out");
    }
}

/// Read one request: the head, then `Content-Length` bytes of body.
async fn read_request(socket: &mut tokio::net::TcpStream) -> Option<Recorded> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, length) = loop {
        let read = socket.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&raw);
        if let Some(head_end) = text.find("\r\n\r\n") {
            let length = text[..head_end]
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            break (head_end, length);
        }
    };
    while raw.len() < head_end + 4 + length {
        let read = socket.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let headers = text[..head_end.min(text.len())]
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let mut first = text.lines().next()?.split_whitespace();
    let method = first.next()?.to_owned();
    let target = first.next()?.to_owned();
    let (path, query) = target.split_once('?').map_or_else(
        || (target.clone(), String::new()),
        |(p, q)| (p.to_owned(), q.to_owned()),
    );
    let body_start = (head_end + 4).min(text.len());
    let body_end = (head_end + 4 + length).min(text.len());
    Some(Recorded {
        method,
        path,
        query,
        headers,
        body: text[body_start..body_end].to_owned(),
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    }
}

/// An ok Subsonic envelope around `inner` (a JSON object's fields, or empty).
pub fn subsonic_ok(inner: &str) -> String {
    let sep = if inner.is_empty() { "" } else { "," };
    format!(
        r#"{{"subsonic-response":{{"status":"ok","version":"1.16.1","type":"navidrome","openSubsonic":true{sep}{inner}}}}}"#
    )
}

/// A failed Subsonic envelope with `code`.
pub fn subsonic_failed(code: i64, message: &str) -> String {
    format!(
        r#"{{"subsonic-response":{{"status":"failed","version":"1.16.1","error":{{"code":{code},"message":"{message}"}}}}}}"#
    )
}

/// The `getOpenSubsonicExtensions` answer advertising `names`.
pub fn extensions(names: &[&str]) -> String {
    let list: Vec<String> = names
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","versions":[1]}}"#))
        .collect();
    subsonic_ok(&format!(r#""openSubsonicExtensions":[{}]"#, list.join(",")))
}

/// A server that answers every request with a 307 to `target` (another
/// server's base URL with `localhost` for its host, so the hop changes host),
/// and the server it points at. The second records whatever reaches it.
pub async fn redirect_to_another_host() -> (ScriptedServer, ScriptedServer) {
    let elsewhere = ScriptedServer::start(|_| (200, "{}".to_owned())).await;
    let port = url::Url::parse(&elsewhere.base_url)
        .ok()
        .and_then(|u| u.port())
        .expect("a port");
    let redirecting = ScriptedServer::start_with_headers(
        vec![(
            "Location".to_owned(),
            format!("http://localhost:{port}/elsewhere"),
        )],
        |_| (307, String::new()),
    )
    .await;
    (redirecting, elsewhere)
}

/// The songs API of `server`, signed in.
pub fn songs_api_of(server: &ScriptedServer) -> super::songs::SongsApiService {
    let url = url::Url::parse(&server.base_url).expect("server url");
    super::songs::SongsApiService::new(super::client::ApiClient::new(url, "jwt".to_owned()))
}
