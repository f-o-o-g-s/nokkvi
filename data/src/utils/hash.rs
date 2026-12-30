//! Names for cache files made from strings no file system could hold (a URL, a
//! server and user).

use md5::{Digest, Md5};

/// The MD5 of `s` in hex. A name, not a secret: files already on disk are
/// found by it, so it never changes.
pub(crate) fn hex_md5(s: &str) -> String {
    Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
