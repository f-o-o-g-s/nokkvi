//! A small HTTP server for the tests of the readers that fetch a song.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// How [`spawn_chunk_server`] answers a Range request.
#[derive(Clone, Copy)]
pub(crate) enum ChunkReply {
    /// Like `http.ServeContent`: a 206 for exactly the range asked for.
    WellBehaved,
    /// The Range header stripped on the way: 200 and the whole file.
    IgnoresRange,
    /// A 206 for the range one byte later than asked.
    WrongStart,
    /// A 206 for only the first 1000 bytes of the range asked.
    Capped,
    /// The first answer says it is the whole range and stops after 1000
    /// bytes; every later one is whole.
    CutOnce,
    /// [`Self::WellBehaved`], 20 ms later: a server some way off.
    FarAway,
}

/// A server answering Range requests for `body` per `reply`. Returns the
/// URL and the number of GETs served.
pub(crate) async fn spawn_chunk_server(
    reply: ChunkReply,
    body: Vec<u8>,
) -> (String, Arc<AtomicUsize>) {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let body = Arc::new(body);
    let served = Arc::new(AtomicUsize::new(0));
    let count = served.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let body = body.clone();
            let count = count.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let len = socket.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..len]).into_owned();
                let is_get = text.starts_with("GET ");
                let nth = count.fetch_add(usize::from(is_get), Ordering::SeqCst);
                if matches!(reply, ChunkReply::FarAway) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                let (start, end) = text
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("range")
                            .then(|| value.trim().to_owned())
                    })
                    .and_then(|r| {
                        let (start, end) = r.strip_prefix("bytes=")?.split_once('-')?;
                        // `bytes=N-` asks for everything from N on.
                        let end = match end {
                            "" => usize::MAX,
                            end => end.parse().ok()?,
                        };
                        Some((start.parse::<usize>().ok()?, end))
                    })
                    .unwrap_or((0, body.len() - 1));
                let end = end.min(body.len() - 1);
                let (status, range, payload) = match reply {
                    ChunkReply::CutOnce if nth == 0 => (
                        "206 Partial Content",
                        Some((start, end)),
                        &body[start..start + 1_000],
                    ),
                    ChunkReply::WellBehaved | ChunkReply::CutOnce | ChunkReply::FarAway => (
                        "206 Partial Content",
                        Some((start, end)),
                        &body[start..=end],
                    ),
                    ChunkReply::IgnoresRange => ("200 OK", None, &body[..]),
                    ChunkReply::WrongStart => {
                        let (s, e) = (start + 1, (end + 1).min(body.len() - 1));
                        ("206 Partial Content", Some((s, e)), &body[s..=e])
                    }
                    ChunkReply::Capped => {
                        let e = (start + 999).min(end);
                        ("206 Partial Content", Some((start, e)), &body[start..=e])
                    }
                };
                let mut headers = format!(
                    "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n",
                    payload.len()
                );
                if let Some((s, e)) = range {
                    headers.push_str(&format!("Content-Range: bytes {s}-{e}/{}\r\n", body.len()));
                }
                headers.push_str("Connection: close\r\n\r\n");
                let _ = socket.write_all(headers.as_bytes()).await;
                if is_get {
                    let _ = socket.write_all(payload).await;
                }
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/rest/stream?id=s1"), served)
}

pub(crate) fn body_of(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}
