//! The desktop's file dialogs.
//!
//! Every dialog opens through here (`clippy.toml` refuses rfd's own calls
//! anywhere else), because a test build opens none: a handler test that runs
//! its work must not leave a dialog on the desktop of whoever runs
//! `cargo test`. There the user dismissed it.

use rfd::{AsyncFileDialog, FileHandle};

/// Ask for a file to read. `None` when the dialog was dismissed.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place an open dialog starts"
)]
pub(crate) async fn pick_file(dialog: AsyncFileDialog) -> Option<FileHandle> {
    if cfg!(test) {
        return None;
    }
    dialog.pick_file().await
}

/// Ask where to save a file. `None` when the dialog was dismissed.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place a save dialog starts"
)]
pub(crate) async fn save_file(dialog: AsyncFileDialog) -> Option<FileHandle> {
    if cfg!(test) {
        return None;
    }
    dialog.save_file().await
}

#[cfg(test)]
mod tests {
    use futures::FutureExt;

    use super::*;

    /// Answered at the first look: a real dialog waits for the desktop.
    #[test]
    fn a_test_build_opens_no_dialog() {
        let picked = pick_file(AsyncFileDialog::new()).now_or_never();
        assert!(matches!(picked, Some(None)), "an open dialog was asked for");
        let saved = save_file(AsyncFileDialog::new()).now_or_never();
        assert!(matches!(saved, Some(None)), "a save dialog was asked for");
    }
}
