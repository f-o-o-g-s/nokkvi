//! Dynamic accent: the tick's bookkeeping (what is extracted, shown, held and
//! released). The fit itself is pinned in `theme::dynamic_accent`; the look
//! is the owner's to judge in the running app.
//!
//! `theme::set_dynamic_accent` writes process-global theme state, so every
//! test that lets a seed through takes `THEME_MODE_LOCK` and leaves the
//! global clear.

use iced::widget::image::Handle;

use super::sse_slot_guard;
use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message, PlaybackMessage},
    state::{ACCENT_HOLD_TICKS, THEME_EDIT_SETTLE_TICKS},
    test_helpers::*,
    theme::{self, AccentSeed, CoverPalette, THEME_MODE_LOCK},
};

fn png_of(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 4, image::Rgba([rgb[0], rgb[1], rgb[2], 255]))
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encode png");
    out.into_inner()
}

fn seed() -> AccentSeed {
    AccentSeed {
        lightness: 0.6,
        chroma: 0.2,
        hue: 0.5,
    }
}

fn tick(app: &mut Nokkvi) {
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
}

fn extracted(
    app: &mut Nokkvi,
    owner: &str,
    source: iced::advanced::image::Id,
    seed: Option<AccentSeed>,
) {
    let _ = app.update(Message::Artwork(ArtworkMessage::AccentExtracted {
        owner: owner.to_string(),
        source,
        palette: seed.map(CoverPalette::single),
    }));
}

/// A playing app with the accent setting alone on: songs s1 / s2 queued, s1
/// current, and s1's album mini cached.
fn accent_app() -> (Nokkvi, iced::advanced::image::Id) {
    let mut app = test_app();
    app.settings.dynamic_accent = true;
    app.settings.dynamic_visualizer = false;
    app.playback.playing = true;
    app.library.queue_songs = vec![
        make_queue_song("s1", "T", "A", "Al"),
        make_queue_song("s2", "T2", "A", "Al2"),
    ]
    .into();
    app.scrobble.tracked_song_id = Some("s1".to_string());
    let handle = Handle::from_bytes(png_of([200, 30, 30]));
    let id = handle.id();
    app.artwork.album_art.put("album_s1".to_string(), handle);
    (app, id)
}

/// `accent_app` with s1's seed extracted and on screen.
fn shown_app() -> (Nokkvi, iced::advanced::image::Id) {
    let (mut app, id) = accent_app();
    tick(&mut app);
    extracted(&mut app, "album_s1", id, Some(seed()));
    tick(&mut app);
    assert!(
        app.dynamic_accent.applied,
        "fixture: the accent is on screen"
    );
    (app, id)
}

#[test]
fn the_setting_off_does_no_work() {
    let (mut app, _id) = accent_app();
    app.settings.dynamic_accent = false;
    tick(&mut app);
    assert_eq!(app.dynamic_accent.pending, None);
    assert_eq!(app.dynamic_accent.shown, None);
    assert!(!app.dynamic_accent.applied);
}

#[test]
fn the_playing_cover_is_read_once() {
    let (mut app, id) = accent_app();
    tick(&mut app);
    assert_eq!(
        app.dynamic_accent.pending,
        Some(("album_s1".to_string(), id)),
        "extraction requested"
    );
    tick(&mut app);
    assert_eq!(
        app.dynamic_accent.pending,
        Some(("album_s1".to_string(), id)),
        "requested once, not per tick"
    );
    assert!(
        !app.dynamic_accent.applied,
        "nothing shown before the seed lands"
    );
}

#[test]
fn an_extracted_seed_becomes_the_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, id) = accent_app();
    tick(&mut app);
    extracted(&mut app, "album_s1", id, Some(seed()));
    assert_eq!(app.dynamic_accent.pending, None);
    tick(&mut app);
    assert!(app.dynamic_accent.applied);
    assert_eq!(
        app.dynamic_accent.shown,
        Some(("album_s1".to_string(), Some(id)))
    );
    assert_eq!(theme::dynamic_accent_seed(), Some(seed()));
    tick(&mut app);
    assert_eq!(app.dynamic_accent.pending, None, "not read again");

    theme::set_dynamic_accent(None);
}

#[test]
fn a_colorless_cover_keeps_the_theme_accent() {
    let (mut app, id) = accent_app();
    tick(&mut app);
    extracted(&mut app, "album_s1", id, None);
    tick(&mut app);
    assert!(!app.dynamic_accent.applied);
    assert_eq!(
        app.dynamic_accent.shown,
        Some(("album_s1".to_string(), Some(id))),
        "settled, so the cover is not read again"
    );
    tick(&mut app);
    assert_eq!(app.dynamic_accent.pending, None);
}

/// A skip can pass through a stopped state for a tick or two; the accent
/// holds through it, and only a real stop returns to the theme accent.
#[test]
fn stopping_returns_to_the_theme_accent_after_a_hold() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.playback.playing = false;
    app.playback.paused = false;
    for _ in 0..ACCENT_HOLD_TICKS {
        tick(&mut app);
        assert!(app.dynamic_accent.applied, "held through a brief stop");
    }
    tick(&mut app);
    assert!(!app.dynamic_accent.applied);
    assert_eq!(app.dynamic_accent.shown, None);
    assert_eq!(theme::dynamic_accent_seed(), None);
}

/// Checked past the hold a stop gets, which would hide the accent going.
#[test]
fn pausing_keeps_the_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.playback.playing = false;
    app.playback.paused = true;
    for _ in 0..=ACCENT_HOLD_TICKS + 1 {
        tick(&mut app);
    }
    assert!(app.dynamic_accent.applied);

    theme::set_dynamic_accent(None);
}

/// A stop shorter than the hold, then play again: the accent never left.
#[test]
fn a_brief_stop_between_tracks_keeps_the_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.playback.playing = false;
    tick(&mut app);
    tick(&mut app);
    app.playback.playing = true;
    tick(&mut app);
    assert!(app.dynamic_accent.applied);
    assert_eq!(app.dynamic_accent.idle_ticks, 0);

    theme::set_dynamic_accent(None);
}

/// Turning the setting off is immediate, with no hold.
#[test]
fn turning_the_setting_off_returns_to_the_theme_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.settings.dynamic_accent = false;
    tick(&mut app);
    assert!(!app.dynamic_accent.applied);
    assert_eq!(theme::dynamic_accent_seed(), None);
}

/// A new track whose cover has not arrived keeps the previous accent for a
/// moment (one change, not two), and falls back to the theme accent if none
/// shows up. It requests nothing: playback already warms that cover.
#[test]
fn a_track_without_art_holds_then_falls_back() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.scrobble.tracked_song_id = Some("s2".to_string());
    for _ in 0..ACCENT_HOLD_TICKS {
        tick(&mut app);
        assert!(
            app.dynamic_accent.applied,
            "held while the cover may still arrive"
        );
    }
    tick(&mut app);
    assert!(
        !app.dynamic_accent.applied,
        "no cover: back to the theme accent"
    );
    assert_eq!(
        app.dynamic_accent.shown,
        Some(("album_s2".to_string(), None))
    );
    assert_eq!(theme::dynamic_accent_seed(), None);
}

#[test]
fn a_cover_arriving_during_the_hold_is_read() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.scrobble.tracked_song_id = Some("s2".to_string());
    tick(&mut app);
    let handle = Handle::from_bytes(png_of([30, 60, 200]));
    let id2 = handle.id();
    app.artwork.album_art.put("album_s2".to_string(), handle);
    tick(&mut app);
    assert_eq!(
        app.dynamic_accent.pending,
        Some(("album_s2".to_string(), id2))
    );
    assert!(
        app.dynamic_accent.applied,
        "the old accent stays until the new seed lands"
    );

    theme::set_dynamic_accent(None);
}

#[test]
fn a_replayed_album_recolors_from_the_cache() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, id) = shown_app();
    // Move to s2 (no art) and let the hold run out.
    app.scrobble.tracked_song_id = Some("s2".to_string());
    for _ in 0..=ACCENT_HOLD_TICKS {
        tick(&mut app);
    }
    assert!(!app.dynamic_accent.applied);
    // Back to s1: its seed is remembered.
    app.scrobble.tracked_song_id = Some("s1".to_string());
    tick(&mut app);
    assert!(app.dynamic_accent.applied, "recolored on the first tick");
    assert_eq!(app.dynamic_accent.pending, None, "without a second read");
    assert_eq!(
        app.dynamic_accent.shown,
        Some(("album_s1".to_string(), Some(id)))
    );

    theme::set_dynamic_accent(None);
}

/// The large cover landing after the mini was read must not re-read the same
/// album and nudge the accent mid-track.
#[test]
fn a_second_size_of_the_same_cover_is_not_read_again() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, id) = shown_app();
    app.artwork.large_artwork.put(
        "album_s1".to_string(),
        Handle::from_bytes(png_of([200, 30, 30])),
    );
    tick(&mut app);
    assert_eq!(app.dynamic_accent.pending, None);
    assert_eq!(
        app.dynamic_accent.shown,
        Some(("album_s1".to_string(), Some(id)))
    );

    theme::set_dynamic_accent(None);
}

/// A refreshed cover (a new handle replacing the one the seed came from) is
/// read again.
#[test]
fn a_replaced_cover_is_read_again() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    let fresh = Handle::from_bytes(png_of([30, 200, 60]));
    let fresh_id = fresh.id();
    app.artwork.album_art.put("album_s1".to_string(), fresh);
    tick(&mut app);
    assert_eq!(
        app.dynamic_accent.pending,
        Some(("album_s1".to_string(), fresh_id))
    );

    theme::set_dynamic_accent(None);
}

/// A result for a track that is no longer playing is remembered, not shown.
#[test]
fn a_late_result_for_another_track_is_not_shown() {
    let (mut app, id) = accent_app();
    tick(&mut app);
    app.scrobble.tracked_song_id = Some("s2".to_string());
    extracted(&mut app, "album_s1", id, Some(seed()));
    tick(&mut app);
    assert!(!app.dynamic_accent.applied);
    assert!(app.dynamic_accent.seeds.contains("album_s1"));
}

#[test]
fn logout_clears_the_accent_and_its_cache() {
    let _sse = sse_slot_guard();
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    assert!(!app.dynamic_accent.applied);
    assert_eq!(app.dynamic_accent.shown, None);
    assert!(app.dynamic_accent.seeds.is_empty());
    assert_eq!(theme::dynamic_accent_seed(), None);
}

/// "Visualizer From Album Art" alone: the cover is read and the visualizer
/// colors follow it, while the accent stays the theme's.
#[test]
fn the_visualizer_can_follow_the_cover_without_the_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, id) = accent_app();
    app.settings.dynamic_accent = false;
    app.settings.dynamic_visualizer = true;
    tick(&mut app);
    assert_eq!(
        app.dynamic_accent.pending,
        Some(("album_s1".to_string(), id)),
        "the cover is read for the visualizer alone"
    );
    extracted(&mut app, "album_s1", id, Some(seed()));
    tick(&mut app);
    assert!(app.dynamic_accent.applied);
    assert!(
        !theme::dynamic_accent_active(),
        "the accent stays the theme's"
    );
    assert!(theme::cover_milkdrop().is_some(), "the visualizer follows");

    theme::set_dynamic_accent(None);
}

/// Flipping either switch while a track plays re-applies what is on screen
/// at once, without reading the cover again; both off returns to the theme.
#[test]
fn flipping_a_switch_reapplies_without_a_new_read() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    assert!(theme::cover_milkdrop().is_none(), "fixture: accent only");

    app.settings.dynamic_visualizer = true;
    tick(&mut app);
    assert_eq!(app.dynamic_accent.pending, None, "no second read");
    assert!(theme::dynamic_accent_active());
    assert!(theme::cover_milkdrop().is_some());

    app.settings.dynamic_accent = false;
    tick(&mut app);
    assert!(!theme::dynamic_accent_active());
    assert!(theme::cover_milkdrop().is_some());
    assert!(app.dynamic_accent.applied);

    app.settings.dynamic_visualizer = false;
    tick(&mut app);
    assert!(!app.dynamic_accent.applied);
    assert!(theme::cover_milkdrop().is_none());
}

/// The review's case: the shown album's palette fell out of the seed cache,
/// then a setting flipped. The colors on screen must survive the flip.
#[test]
fn a_settings_flip_survives_an_evicted_cache_entry() {
    let _guard = THEME_MODE_LOCK.lock();
    let (mut app, _id) = shown_app();
    app.dynamic_accent.seeds.clear();
    app.settings.dynamic_visualizer = true;
    tick(&mut app);
    assert!(app.dynamic_accent.applied, "still on screen");
    assert!(theme::dynamic_accent_active());
    assert!(
        theme::cover_milkdrop().is_some(),
        "and now the visualizer too"
    );

    theme::set_dynamic_accent(None);
}

fn toasts(app: &Nokkvi) -> Vec<String> {
    app.toast.toasts.iter().map(|t| t.message.clone()).collect()
}

fn reloaded(app: &mut Nokkvi) {
    let _ = app.update(Message::ThemeConfigReloaded);
}

fn settled(app: &mut Nokkvi) {
    for _ in 0..THEME_EDIT_SETTLE_TICKS {
        tick(app);
    }
}

/// Picking a theme changes neither switch, so its toast says which colors the
/// album art still stands in for: with nothing playing too, when the theme's
/// own accent is on screen until the first song.
#[test]
fn picking_a_theme_says_what_the_album_art_still_colors() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = THEME_MODE_LOCK.lock();
    for (accent, visualizer, says) in [
        (false, false, "Applied theme: Svalbard"),
        (
            true,
            true,
            "Applied theme: Svalbard. While music plays, album art colors the accent and \
             visualizer.",
        ),
        (
            true,
            false,
            "Applied theme: Svalbard. While music plays, album art colors the accent.",
        ),
        (
            false,
            true,
            "Applied theme: Svalbard. While music plays, album art colors the visualizer.",
        ),
    ] {
        let mut app = test_app();
        app.settings.dynamic_accent = accent;
        app.settings.dynamic_visualizer = visualizer;
        app.apply_theme_preset("svalbard", "Svalbard");
        assert_eq!(toasts(&app), [says]);
        assert_eq!(app.settings.dynamic_accent, accent);
        assert_eq!(app.settings.dynamic_visualizer, visualizer);
    }
}

/// A theme file edited by hand reloads without a word. Where the cover hides
/// what changed, the edit seems to do nothing, so nokkvi says so, once a run:
/// a tool that rewrites the theme all day is not a nag.
#[test]
fn an_edit_the_cover_hides_is_said_once() {
    let _guard = THEME_MODE_LOCK.lock();
    let mut app = test_app();
    // The reload reads the default theme (Svalbard) in a test, so coming from
    // another one is an edit of every color.
    let edit = |app: &mut Nokkvi, cover: bool| {
        theme::wear_builtin_theme("dracula");
        if cover {
            theme::set_dynamic_accent(Some(seed()));
        }
        reloaded(app);
        settled(app);
    };
    edit(&mut app, false);
    assert!(toasts(&app).is_empty(), "the edit is on screen");
    edit(&mut app, true);
    let said = [
        "Accent From Album Art is hiding some of this theme's colors. To see them, turn it off \
         in Settings → Theme.",
    ];
    assert_eq!(toasts(&app), said);
    edit(&mut app, true);
    assert_eq!(toasts(&app), said, "once a run");

    theme::set_dynamic_accent(None);
}

/// Both switches by name, so the wrong one is not turned off.
#[test]
fn a_hidden_edit_names_every_switch_that_hides_it() {
    let _guard = THEME_MODE_LOCK.lock();
    for (accent, visualizer, says) in [
        (
            true,
            true,
            "Accent and Visualizer From Album Art are hiding some of this theme's colors. To see \
             them, turn them off in Settings → Theme.",
        ),
        (
            false,
            true,
            "Visualizer From Album Art is hiding some of this theme's colors. To see them, turn \
             it off in Settings → Theme.",
        ),
    ] {
        let mut app = test_app();
        theme::wear_builtin_theme("dracula");
        theme::set_cover_colors(
            Some(CoverPalette::single(seed())),
            theme::CoverFollow { accent, visualizer },
        );
        reloaded(&mut app);
        settled(&mut app);
        assert_eq!(toasts(&app), [says]);
    }
    theme::set_dynamic_accent(None);
}

/// An edit is judged by what it leaves, not by the moment an editor has
/// emptied the file it is about to write: nokkvi reads the default theme then.
/// The one notice is kept for an edit that needs it.
#[test]
fn an_edit_is_judged_once_it_settles() {
    let _guard = THEME_MODE_LOCK.lock();
    let mut app = test_app();
    // The file holds Svalbard before and after, another palette in between.
    theme::reload_theme();
    theme::set_dynamic_accent(Some(seed()));
    reloaded(&mut app);
    theme::wear_builtin_theme("dracula");
    theme::set_dynamic_accent(Some(seed()));
    reloaded(&mut app);
    settled(&mut app);
    assert!(toasts(&app).is_empty(), "nothing the cover hides changed");
    assert!(!app.dynamic_accent.hidden_edit_told);

    theme::set_dynamic_accent(None);
}
