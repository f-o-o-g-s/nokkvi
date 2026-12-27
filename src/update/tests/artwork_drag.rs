//! Tests for the shared `handle_artwork_vertical_drag` handler.
//!
//! Covers Audit finding #5 (2026-05-11 artwork audit): the new
//! Always-Vertical drag handler had no test. Both `Change` and `Commit`
//! variants must land the new percentage in the live theme atomic
//! (`crate::theme::artwork_vertical_height_pct`). That the let-go place is
//! also saved, for both dividers, is the last test's.
//!
//! Both places are theme state, which each test thread has a copy of. The
//! tests below put them back, for a run on one thread.

use crate::{
    app_message::Message, test_helpers::test_app, test_session::Session, views::AlbumsMessage,
    widgets::artwork_split_handle::DragEvent,
};

/// The two dividers' places, put back when it is let go.
struct ShareGuard {
    _lock: crate::theme::ThemeModeGuard,
    height: f32,
    width: f32,
}

impl ShareGuard {
    fn take() -> Self {
        let lock = crate::theme::THEME_MODE_LOCK.lock();
        Self {
            _lock: lock,
            height: crate::theme::artwork_vertical_height_pct(),
            width: crate::theme::artwork_column_width_pct(),
        }
    }
}

impl Drop for ShareGuard {
    fn drop(&mut self) {
        crate::theme::set_artwork_vertical_height_pct(self.height);
        crate::theme::set_artwork_column_width_pct(self.width);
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
}

/// Let go, a divider keeps its place for the next launch: the one under a
/// stacked cover and the one beside the cover column.
#[test]
fn a_dividers_place_is_saved_when_it_is_let_go() {
    let _guard = ShareGuard::take();
    let mut session = Session::start();
    for (message, saved) in [
        (
            AlbumsMessage::ArtworkColumnVerticalDrag(DragEvent::Commit(0.62)),
            (|s| s.saved().artwork_vertical_height_pct) as fn(&Session) -> f32,
        ),
        (
            AlbumsMessage::ArtworkColumnDrag(DragEvent::Commit(0.31)),
            |s| s.saved().artwork_column_width_pct,
        ),
    ] {
        let was = saved(&session);
        let what = format!("{message:?} is saved");
        session.send(Message::Albums(message));
        session.until(&what, |s| saved(s) != was);
    }
    let saved = session.saved();
    assert_eq!(saved.artwork_vertical_height_pct, 0.62);
    assert_eq!(saved.artwork_column_width_pct, 0.31);
}
