//! Tells a fragmented MP4 from a whole one while the format probe reads it.
//!
//! Only a whole MP4's header names where its sound ends; a fragmented one can
//! name its first fragment's length. Symphonia doesn't say which kind it
//! opened, but it tells them apart by one thing, an `mvex` atom in the
//! header, and the probe reads every atom's name through the source. So the
//! source is watched for that name. The four letters turning up by chance (in
//! a cover, say) only make a whole file count as fragmented, which is the
//! safe side: such a file is read until its reader finds the end.

use std::{
    io::{Read, Result, Seek, SeekFrom},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use symphonia::core::io::MediaSource;

const NAME: &[u8; 4] = b"mvex";

/// Whether the watched source has shown an `mvex` atom. Dropped, the watch
/// ends.
pub(super) struct FragmentMark(Arc<AtomicBool>);

impl FragmentMark {
    /// `source`, watched as it is read, and the mark it sets.
    pub(super) fn watch(source: Box<dyn MediaSource>) -> (Box<dyn MediaSource>, Self) {
        let seen = Arc::new(AtomicBool::new(false));
        let watched = WatchedSource {
            source,
            seen: Arc::downgrade(&seen),
            tail: Vec::with_capacity(2 * NAME.len()),
        };
        (Box::new(watched), Self(seen))
    }

    pub(super) fn seen(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

struct WatchedSource {
    source: Box<dyn MediaSource>,
    seen: Weak<AtomicBool>,
    /// The last bytes read, where a name cut by the end of a read starts.
    tail: Vec<u8>,
}

impl WatchedSource {
    fn look_at(&mut self, bytes: &[u8]) {
        let Some(seen) = self.seen.upgrade() else {
            return;
        };
        let cut = NAME.len() - 1;
        let holds_name = |bytes: &[u8]| bytes.windows(NAME.len()).any(|w| w == NAME);
        self.tail.extend_from_slice(&bytes[..bytes.len().min(cut)]);
        if holds_name(&self.tail) || holds_name(bytes) {
            seen.store(true, Ordering::Release);
        }
        if bytes.len() > cut {
            self.tail.clear();
            self.tail.extend_from_slice(&bytes[bytes.len() - cut..]);
        } else {
            self.tail.drain(..self.tail.len().saturating_sub(cut));
        }
    }
}

impl Read for WatchedSource {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let len = self.source.read(buf)?;
        self.look_at(&buf[..len]);
        Ok(len)
    }
}

impl Seek for WatchedSource {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        self.tail.clear();
        self.source.seek(to)
    }
}

impl MediaSource for WatchedSource {
    fn is_seekable(&self) -> bool {
        self.source.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.source.byte_len()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The name is found however the reads cut it, and the bytes come
    /// through as they are.
    #[test]
    fn the_name_is_found_across_reads() {
        let bytes = b"....moov....mvex....".to_vec();
        for piece in 1..=bytes.len() {
            let (mut source, mark) = FragmentMark::watch(Box::new(Cursor::new(bytes.clone())));
            let mut read = Vec::new();
            let mut buf = vec![0; piece];
            loop {
                let len = source.read(&mut buf).unwrap();
                if len == 0 {
                    break;
                }
                read.extend_from_slice(&buf[..len]);
            }
            assert_eq!(read, bytes, "in pieces of {piece}");
            assert!(mark.seen(), "in pieces of {piece}");
        }
    }

    /// Bytes on either side of a jump are no neighbours.
    #[test]
    fn a_name_is_not_put_together_across_a_seek() {
        let (mut source, mark) = FragmentMark::watch(Box::new(Cursor::new(b"mv..ex".to_vec())));
        let mut two = [0; 2];
        source.read_exact(&mut two).unwrap();
        source.seek(SeekFrom::Start(4)).unwrap();
        source.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"ex");
        assert!(!mark.seen());
    }
}
