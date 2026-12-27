//! HTTP reader for a file read once from front to back: the waveform scan.
//!
//! Playback's range reader ([`super::range_http_reader`]) asks for a file in
//! 256 KB pieces, each a round trip to the server, which suits a song read at
//! its own pace. A scan wants the whole file at once, so this reader asks for
//! long runs of it and reads each as it arrives. Three things keep it from
//! simply asking for all of it in one go:
//!
//! - **Playback comes first.** One long answer fills the link's queue, and a
//!   hi-res song playing beside it over a distant link then drops out. So a run
//!   is short enough to be over soon, and none is asked for or read on while
//!   playback is fetching ([`PlaybackLink`]).
//! - **Demuxers jump.** A probe looks at the file's end, and a chaptered M4A
//!   leaves the audio for the chapter track and comes back at every chapter.
//!   Pieces read stay in a small store, and a piece from elsewhere is fetched by
//!   itself, leaving the run open where it is.
//! - **A scan gets cancelled**, by a skip or a logout: no wait outlasts it by
//!   more than one read's timeout.

use std::{
    io::{Error, ErrorKind, Read, Seek, SeekFrom},
    sync::Arc,
    time::{Duration, Instant},
};

use symphonia::core::io::MediaSource;
use tokio_util::sync::CancellationToken;

use super::range_http_reader::{
    CHUNK_SIZE, ChunkStore, ContentRange, PlaybackLink, RangeHttpReader,
};

/// Pieces asked for in one run: 2 MB, a third of a second on a 50 Mbit link.
const RUN_CHUNKS: u64 = 8;

/// Tries in a row for one piece before the file counts as unreadable.
const MAX_TRIES: u32 = 4;

/// Longest one piece waits for playback to finish fetching. A link playback
/// keeps busy for longer has no room for a scan: at a piece per wait the scan
/// falls under its speed floor and gives up.
const YIELD_MAX: Duration = Duration::from_secs(2);
const YIELD_POLL: Duration = Duration::from_millis(10);

/// An open answer, read piece by piece.
struct Run {
    response: reqwest::blocking::Response,
    /// The piece its next byte starts.
    next: u64,
    /// The first piece it no longer holds.
    end: u64,
}

/// Why a piece did not come.
enum FetchError {
    /// The network's doing: worth another try.
    Retry(String),
    /// The server's word: the same answer comes back every time.
    Refused(String),
    Cancelled,
}

pub(super) struct FrontToBackReader {
    client: reqwest::blocking::Client,
    url: String,
    content_length: u64,
    position: u64,
    store: ChunkStore,
    run: Option<Run>,
    /// The piece after the last one fetched by itself: asked for next, the
    /// reading has moved there and the run follows.
    after_lone: Option<u64>,
    /// Set once the file proved unreadable: every later read ends at once,
    /// where the decoder would try a failed read again and again.
    given_up: bool,
    /// Playback's fetches, which go first.
    playback: PlaybackLink,
    cancel: CancellationToken,
}

impl FrontToBackReader {
    pub(super) fn new(url: String, content_length: u64, cancel: CancellationToken) -> Self {
        Self {
            client: RangeHttpReader::create_client(),
            url,
            content_length,
            position: 0,
            store: ChunkStore::new(),
            run: None,
            after_lone: None,
            given_up: false,
            playback: PlaybackLink::of_the_app(),
            cancel,
        }
    }

    /// How many bytes piece `idx` holds.
    fn chunk_len(&self, idx: u64) -> u64 {
        CHUNK_SIZE.min(self.content_length - idx * CHUNK_SIZE)
    }

    /// Ask for up to `chunks` pieces from piece `first` on.
    fn open_run(&self, first: u64, chunks: u64) -> Result<Run, FetchError> {
        let start = first * CHUNK_SIZE;
        let end = ((first + chunks) * CHUNK_SIZE).min(self.content_length);
        let response = self
            .client
            .get(&self.url)
            .header("Range", format!("bytes={start}-{}", end - 1))
            .send()
            // The URL carries the credential.
            .map_err(|e| FetchError::Retry(e.without_url().to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(FetchError::Refused(format!(
                "HTTP Range request failed with status: {status}"
            )));
        }
        let held = chunks_held(
            status,
            response.headers(),
            response.content_length(),
            first,
            self.content_length,
        );
        match held {
            Some(end) => Ok(Run {
                response,
                next: first,
                end,
            }),
            None => Err(FetchError::Refused(format!(
                "HTTP Range request for bytes {start}-{} was answered with another part of \
                 the stream ({status})",
                end - 1
            ))),
        }
    }

    /// Read `run`'s next piece into the store.
    fn read_chunk(&mut self, run: &mut Run) -> Result<(), FetchError> {
        let idx = run.next;
        let mut bytes = vec![0; self.chunk_len(idx) as usize];
        run.response
            .read_exact(&mut bytes)
            .map_err(|e| FetchError::Retry(format!("reading piece {idx}: {:?}", e.kind())))?;
        self.store.insert(idx, Arc::new(bytes));
        run.next += 1;
        Ok(())
    }

    /// Wait while playback is fetching, at most [`YIELD_MAX`].
    fn yield_to_playback(&self) {
        let deadline = Instant::now() + YIELD_MAX;
        while self.playback.is_busy() && !self.cancel.is_cancelled() && Instant::now() < deadline {
            std::thread::sleep(YIELD_POLL);
        }
    }

    /// Bring piece `idx` into the store.
    fn fetch(&mut self, idx: u64) -> Result<(), FetchError> {
        self.yield_to_playback();
        if self.cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        // Taken out, so an error on the way leaves no half-read answer behind.
        let mut run = match self.run.take() {
            // On its way. One piece skipped over is read on through.
            Some(mut run) if idx < run.end && (run.next..=run.next + 1).contains(&idx) => {
                if idx > run.next {
                    self.read_chunk(&mut run)?;
                }
                run
            }
            // Somewhere else: this piece by itself, and the run stays open.
            Some(run) if idx != run.next && self.after_lone != Some(idx) => {
                self.run = Some(run);
                let mut lone = self.open_run(idx, 1)?;
                self.after_lone = Some(idx + 1);
                return self.read_chunk(&mut lone);
            }
            // The next run, or the first one of a new place.
            _ => self.open_run(idx, RUN_CHUNKS)?,
        };
        self.read_chunk(&mut run)?;
        // Kept when read to its end too: its place says where the next goes on.
        self.run = Some(run);
        Ok(())
    }

    /// Piece `idx`, from the store or the server, tried again when the
    /// connection drops.
    fn chunk(&mut self, idx: u64) -> std::io::Result<Arc<Vec<u8>>> {
        let mut tries = 0;
        loop {
            if let Some(bytes) = self.store.get(idx) {
                return Ok(bytes);
            }
            let why = match self.fetch(idx) {
                Ok(()) => continue,
                // The decoder hands its caller an empty buffer on this kind,
                // and the scan then sees that it was cancelled.
                Err(FetchError::Cancelled) => {
                    return Err(Error::new(ErrorKind::TimedOut, "cancelled"));
                }
                Err(FetchError::Refused(why)) => why,
                Err(FetchError::Retry(why)) => {
                    tries += 1;
                    if tries < MAX_TRIES {
                        tracing::debug!(
                            "📥 [HTTP] Front-to-back read: try {tries}/{MAX_TRIES} failed: {why}"
                        );
                        self.client = RangeHttpReader::create_client();
                        self.pause(Duration::from_millis(500 * u64::from(tries)));
                        continue;
                    }
                    why
                }
            };
            self.given_up = true;
            self.run = None;
            tracing::debug!("📥 [HTTP] Front-to-back read given up at piece {idx}: {why}");
            return Err(Error::new(ErrorKind::UnexpectedEof, why));
        }
    }

    /// Sleep for `time`, or until cancelled.
    fn pause(&self, time: Duration) {
        let deadline = Instant::now() + time;
        while !self.cancel.is_cancelled() && Instant::now() < deadline {
            std::thread::sleep(YIELD_POLL);
        }
    }
}

/// The first piece past those an answer to a request from piece `first` on
/// holds whole, or `None` when it is not that part of the file. An answer
/// capped short of the range asked is taken for what it holds, and from the
/// file's start a 200 with all of it (a proxy that strips Range).
fn chunks_held(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    answer_length: Option<u64>,
    first: u64,
    content_length: u64,
) -> Option<u64> {
    let last_byte = if status == reqwest::StatusCode::PARTIAL_CONTENT {
        let range = ContentRange::of(headers)?;
        if range.start != Some(first * CHUNK_SIZE)
            || range.total.is_some_and(|total| total != content_length)
        {
            return None;
        }
        range.end?
    } else {
        if status != reqwest::StatusCode::OK
            || first != 0
            || answer_length.is_some_and(|length| length != content_length)
        {
            return None;
        }
        content_length - 1
    };
    let end = if last_byte + 1 >= content_length {
        content_length.div_ceil(CHUNK_SIZE)
    } else {
        (last_byte + 1) / CHUNK_SIZE
    };
    (end > first).then_some(end)
}

impl Read for FrontToBackReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.position >= self.content_length {
            return Ok(0);
        }
        if self.given_up {
            return Err(Error::new(
                ErrorKind::UnexpectedEof,
                "the file proved unreadable",
            ));
        }
        let idx = self.position / CHUNK_SIZE;
        let chunk = self.chunk(idx)?;
        let from = (self.position % CHUNK_SIZE) as usize;
        let read = buf.len().min(chunk.len() - from);
        buf[..read].copy_from_slice(&chunk[from..from + read]);
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for FrontToBackReader {
    /// Only moves the position: the next read fetches what it needs.
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let to = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::End(p) => self.content_length.saturating_add_signed(p),
            SeekFrom::Current(p) => self.position.saturating_add_signed(p),
        };
        self.position = to.min(self.content_length);
        Ok(self.position)
    }
}

impl MediaSource for FrontToBackReader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.content_length)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::audio::chunk_server::{ChunkReply, body_of, spawn_chunk_server};

    const CHUNK: usize = CHUNK_SIZE as usize;
    /// Three runs, the last one short.
    const LEN: usize = CHUNK * 20 + 1_000;

    async fn reader_over(
        reply: ChunkReply,
        len: usize,
    ) -> (
        FrontToBackReader,
        Vec<u8>,
        Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let body = body_of(len);
        let (url, served) = spawn_chunk_server(reply, body.clone()).await;
        let mut reader = FrontToBackReader::new(url, len as u64, CancellationToken::new());
        reader.playback = PlaybackLink::default();
        (reader, body, served)
    }

    fn read_all(reader: &mut FrontToBackReader) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        tokio::task::block_in_place(|| reader.read_to_end(&mut out))?;
        Ok(out)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_is_read_whole_in_a_request_a_run() {
        let (mut reader, body, served) = reader_over(ChunkReply::WellBehaved, LEN).await;

        assert!(read_all(&mut reader).expect("read it all") == body);
        assert_eq!(served.load(Ordering::SeqCst), 3);
    }

    /// The piece cut off comes again, whole, and nothing before it does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_connection_is_picked_up_where_it_stopped() {
        let (mut reader, body, served) = reader_over(ChunkReply::CutOnce, LEN).await;

        assert!(read_all(&mut reader).expect("read it all") == body);
        assert_eq!(served.load(Ordering::SeqCst), 4);
    }

    /// Jumping between the audio and another track, as a chaptered M4A does at
    /// every chapter, costs a request for each new piece of the other track:
    /// the audio's run stays open, and pieces read are kept.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_jump_away_and_back_leaves_the_run_open() {
        let (mut reader, body, served) = reader_over(ChunkReply::WellBehaved, LEN).await;
        let mut some = [0; 100];

        tokio::task::block_in_place(|| {
            for chapter in 0..7 {
                let audio = chapter * CHUNK + 500;
                reader.seek(SeekFrom::Start(audio as u64)).expect("seek");
                reader.read_exact(&mut some).expect("the audio");
                assert_eq!(some, body[audio..audio + 100]);
                let text = LEN - 1_000 + chapter * 100;
                reader.seek(SeekFrom::Start(text as u64)).expect("seek");
                reader.read_exact(&mut some).expect("the chapter");
                assert_eq!(some, body[text..text + 100]);
            }
        });
        assert_eq!(served.load(Ordering::SeqCst), 2, "one run, one lone piece");
    }

    /// A reading that has moved for good gets a run of its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn reading_on_from_a_new_place_moves_the_run_there() {
        let (mut reader, body, served) = reader_over(ChunkReply::WellBehaved, LEN).await;
        let mut some = [0; 100];

        tokio::task::block_in_place(|| reader.read_exact(&mut some)).expect("the start");
        let place = CHUNK * 10;
        reader.seek(SeekFrom::Start(place as u64)).expect("seek");
        assert!(read_all(&mut reader).expect("the rest") == body[place..]);
        assert_eq!(
            served.load(Ordering::SeqCst),
            4,
            "the start, a lone piece, two runs for the ten after it"
        );
    }

    /// Another part of the file than asked for is never read as the place
    /// asked, and is not asked for again, however often the decoder tries.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_for_another_part_ends_the_read() {
        for (reply, from) in [
            (ChunkReply::WrongStart, 0),
            (ChunkReply::Capped, 0),
            (ChunkReply::IgnoresRange, CHUNK as u64 * 3),
        ] {
            let (mut reader, _body, served) = reader_over(reply, LEN).await;
            reader.seek(SeekFrom::Start(from)).expect("seek");

            for _ in 0..3 {
                let error = read_all(&mut reader).expect_err("not the file");
                assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
            }
            assert_eq!(served.load(Ordering::SeqCst), 1);
        }
    }

    /// A proxy that strips Range sends the whole file, which from byte 0 is
    /// what was asked for and more.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_whole_file_from_a_server_that_ignores_ranges_is_read() {
        let (mut reader, body, served) = reader_over(ChunkReply::IgnoresRange, LEN).await;

        assert!(read_all(&mut reader).expect("read it all") == body);
        assert_eq!(served.load(Ordering::SeqCst), 1);
    }

    /// An answer capped short of the run is read for the whole pieces it holds.
    #[test]
    fn a_capped_answer_counts_for_the_pieces_it_holds() {
        let held = |start: u64, end: u64, total: u64| {
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert(
                reqwest::header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{total}").parse().unwrap(),
            );
            chunks_held(
                reqwest::StatusCode::PARTIAL_CONTENT,
                &headers,
                None,
                2,
                CHUNK_SIZE * 9 + 5,
            )
        };
        let (from, total) = (CHUNK_SIZE * 2, CHUNK_SIZE * 9 + 5);
        assert_eq!(held(from, CHUNK_SIZE * 4 - 1, total), Some(4));
        assert_eq!(held(from, CHUNK_SIZE * 4 + 9, total), Some(4));
        assert_eq!(held(from, total - 1, total), Some(10));
        assert_eq!(held(from, CHUNK_SIZE * 3 - 2, total), None, "no whole one");
        assert_eq!(held(from, total - 1, total + 1), None, "another file");
    }

    /// Playback comes first: nothing is asked for while it is fetching.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_scan_waits_while_playback_fetches() {
        let (mut reader, body, served) = reader_over(ChunkReply::WellBehaved, 1_000).await;
        let playback = reader.playback.fetching();
        let scan = tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            reader.read_to_end(&mut out).map(|_| out)
        });

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(served.load(Ordering::SeqCst), 0, "playback has the link");
        drop(playback);

        assert!(scan.await.unwrap().expect("read it all") == body);
    }

    /// A cancelled scan asks for nothing more, and says so in the kind the
    /// decoder hands back to its caller rather than trying again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_read_ends_at_once() {
        let (mut reader, _body, served) = reader_over(ChunkReply::WellBehaved, LEN).await;
        reader.cancel.cancel();

        let error = read_all(&mut reader).expect_err("cancelled");
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert_eq!(served.load(Ordering::SeqCst), 0);
    }
}
