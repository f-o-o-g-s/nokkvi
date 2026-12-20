//! Tests for the shared `handle_artwork_vertical_drag` handler.
//!
//! Covers Audit finding #5 (2026-05-11 artwork audit): the new
//! Always-Vertical drag handler had no test. Both `Change` and `Commit`
//! variants must land the new percentage in the live theme atomic
//! (`crate::theme::artwork_vertical_height_pct`). The `Commit` path
//! additionally spawns a persistence task via `shell_spawn`; we cannot
//! observe that from a `test_app()` (no `AppService` attached) so we
//! assert only on the observable atomic state per CLAUDE.md's
//! "observable state mutations" rule.
//!
//! Note on parallelism: `artwork_vertical_height_pct` is a process-wide
//! static atomic, read by every test that lays out a stacked cover. The two
//! tests below hold the crate-wide `THEME_MODE_LOCK` while they write it and
//! put it back after, so no other family sees their values.

use crate::{
    app_message::Message, test_helpers::test_app, views::AlbumsMessage,
    widgets::artwork_split_handle::DragEvent,
};

/// The lock every test family that writes the theme atomics holds, with the
/// stacked cover's share put back when it is let go.
struct ShareGuard {
    _lock: parking_lot::MutexGuard<'static, ()>,
    saved: f32,
}

impl ShareGuard {
    fn take() -> Self {
        let lock = crate::theme::THEME_MODE_LOCK.lock();
        Self {
            _lock: lock,
            saved: crate::theme::artwork_vertical_height_pct(),
        }
    }
}

impl Drop for ShareGuard {
    fn drop(&mut self) {
        crate::theme::set_artwork_vertical_height_pct(self.saved);
    }
}

#[test]
fn vertical_drag_change_updates_atomic() {
    let _guard = ShareGuard::take();
    let mut app = test_app();

    let _task = app.update(Message::Albums(AlbumsMessage::ArtworkColumnVerticalDrag(
        DragEvent::Change(0.55),
    )));

    let after = crate::theme::artwork_vertical_height_pct();
    assert!(
        (after - 0.55).abs() < 1e-5,
        "Change(0.55) should land 0.55 in the atomic, got {after}"
    );
}

#[test]
fn vertical_drag_commit_updates_atomic() {
    let _guard = ShareGuard::take();
    let mut app = test_app();

    let _task = app.update(Message::Albums(AlbumsMessage::ArtworkColumnVerticalDrag(
        DragEvent::Commit(0.62),
    )));

    let after = crate::theme::artwork_vertical_height_pct();
    assert!(
        (after - 0.62).abs() < 1e-5,
        "Commit(0.62) should land 0.62 in the atomic, got {after}"
    );
    // The Commit branch additionally calls `shell_spawn(...)` to persist
    // via the settings backend. `test_app()` has no `AppService`, so the
    // spawn is a no-op here; we cannot positively observe it. The atomic
    // assertion above is the observable state mutation guaranteed by the
    // handler regardless of persistence path.
}
