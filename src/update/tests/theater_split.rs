//! Theater Mode's split (`update/theater_split.rs`): when the cover moves over
//! for a song's words, what keeps it there, and what sits where.

use std::time::{Duration, Instant};

use iced::{Color, Rectangle, Size};
use nokkvi_data::types::{
    lyrics::{LrcDocument, LrcLine},
    pane_layout::SHIPPED_LAYOUT,
    player_settings::{ArtworkCover, LyricsMode, TheaterLyrics, VisualizationMode},
    visualizer_config::VisualizerPlacement,
};

use super::{bar_over_cover::BarGuard, cover_card::card::card_app};
use crate::{
    Nokkvi, View,
    app_message::{Message, TheaterMessage},
    state::{SHEET_OUT_MS, SPLIT_DURATION},
    test_helpers::*,
    theme::{self, AccentSeed, CoverPalette},
    update::{
        layout::PlayingSurface,
        theater::tick,
        theater_split::{LOOKUP_HOLD, STOPPED_HOLD, light_colors, split_places},
    },
    widgets::cover_card::{CardRoom, card_size_in},
};

/// Long past any move.
const REST: Duration = Duration::from_secs(2);

fn words() -> LrcDocument {
    LrcDocument {
        lines: (0..4)
            .map(|i| LrcLine {
                time_ms: i * 1000,
                text: format!("line {i}"),
                words: vec![],
            })
            .collect(),
        synced: true,
    }
}

/// `song` plays, its lookup answered with `doc`; `None` while it runs.
fn plays(app: &mut Nokkvi, song: &str, doc: Option<LrcDocument>) {
    app.scrobble.tracked_song_id = Some(song.into());
    app.playback.playing = true;
    if let Some(doc) = doc {
        app.lyrics.doc = doc;
        app.lyrics.matched_song_id = Some(song.into());
    } else {
        app.lyrics.clear();
    }
}

/// Theater Mode in a `width` x `height` window with lyrics in Auto, on a song
/// with words.
fn theater(width: f32, height: f32) -> Nokkvi {
    theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = card_app(View::Albums, SHIPPED_LAYOUT, false);
    app.settings.lyrics_mode = LyricsMode::Auto;
    plays(&mut app, "first", Some(words()));
    let _ = app.handle_window_resized(width, height);
    let _ = app.update(Message::Theater(TheaterMessage::Toggle));
    assert!(app.theater.active);
    app
}

fn tv() -> Nokkvi {
    theater(1920.0, 1080.0)
}

fn open(app: &Nokkvi) -> bool {
    app.theater.split.open
}

// ── When it opens, and what keeps it ───────────────────────────────────

/// Entering on a song with words, the window opens split and at rest; the
/// setting, a station, a hidden cover and a window with no room keep it whole.
#[test]
fn a_song_with_words_splits_the_window_and_nothing_else_does() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    assert!(open(&app));
    assert_eq!(app.theater.split.progress(now), 1.0, "with no move");

    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    tick(&mut app, now);
    assert!(!open(&app), "On the Cover");
    app.settings.theater_lyrics = TheaterLyrics::BesideCover;
    tick(&mut app, now);
    assert!(open(&app));

    theme::set_artwork_cover(ArtworkCover::HideInTheater);
    tick(&mut app, now);
    assert!(!open(&app), "with the cover hidden there is nothing beside");
    theme::set_artwork_cover(ArtworkCover::Show);

    seed_radio_playback(&mut app);
    tick(&mut app, now);
    assert!(!open(&app), "a station has no words");

    assert!(!open(&theater(1000.0, 1080.0)), "too narrow");
}

/// On asks for lyrics on every cover; a song without any still has its cover
/// whole, with the no-match note the panel under it draws.
#[test]
fn mode_on_without_lyrics_stays_whole() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.settings.lyrics_mode = LyricsMode::On;
    plays(&mut app, "second", Some(LrcDocument::default()));
    tick(&mut app, Instant::now());
    assert!(!open(&app));
    assert!(
        app.playing_lyrics(PlayingSurface::Theater).is_some(),
        "the note"
    );
    // While it is looked up the cover is neither frosted nor dimmed: a sheet
    // that lands a moment later goes beside it.
    plays(&mut app, "third", None);
    tick(&mut app, Instant::now());
    assert!(!open(&app));
    assert!(app.playing_lyrics(PlayingSurface::Theater).is_none());
}

/// The next song's lookup finds the window split and leaves it so, for as long
/// as a lookup may take; an answer of none sends the cover back at once.
#[test]
fn the_split_waits_for_the_lookup_and_goes_back_on_none() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    plays(&mut app, "second", None);
    tick(&mut app, now);
    assert!(open(&app), "waiting");
    tick(&mut app, now + LOOKUP_HOLD - Duration::from_millis(50));
    assert!(open(&app), "still waiting");
    tick(&mut app, now + LOOKUP_HOLD);
    assert!(!open(&app), "too long");

    let mut app = tv();
    plays(&mut app, "second", None);
    tick(&mut app, now);
    plays(&mut app, "second", Some(LrcDocument::default()));
    tick(&mut app, now + Duration::from_millis(300));
    assert!(!open(&app), "none found");
    // And a sheet that lands late moves the cover over again.
    plays(&mut app, "second", Some(words()));
    tick(&mut app, now + REST);
    assert!(open(&app));
    // A lookup never opens it.
    let mut app = tv();
    plays(&mut app, "second", Some(LrcDocument::default()));
    tick(&mut app, now);
    plays(&mut app, "third", None);
    tick(&mut app, now + REST);
    assert!(!open(&app), "nothing to show yet");
}

/// Two waits one after the other each get their own time.
#[test]
fn a_skip_through_stopped_keeps_the_split() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    app.playback.playing = false;
    tick(&mut app, now);
    let stopped = now + STOPPED_HOLD - Duration::from_millis(50);
    tick(&mut app, stopped);
    assert!(open(&app), "a moment of nothing between two songs");
    plays(&mut app, "second", None);
    tick(&mut app, stopped);
    tick(&mut app, stopped + LOOKUP_HOLD - Duration::from_millis(50));
    assert!(open(&app), "the lookup's own wait");

    let mut app = tv();
    app.playback.playing = false;
    tick(&mut app, now);
    tick(&mut app, now + STOPPED_HOLD);
    assert!(!open(&app), "stopped for good");
}

/// Toggle Lyrics in Auto closes a split, one that waits for the next song's
/// words too, and brings it back.
#[test]
fn toggle_lyrics_closes_the_split_that_is_on_screen() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    let _ = app.toggle_lyrics();
    tick(&mut app, now);
    assert!(!open(&app));
    let _ = app.toggle_lyrics();
    tick(&mut app, now + REST);
    assert!(open(&app));

    plays(&mut app, "second", None);
    tick(&mut app, now + REST);
    assert!(open(&app), "waiting");
    let _ = app.toggle_lyrics();
    tick(&mut app, now + REST);
    assert!(!open(&app), "the press hides what is on screen");
    plays(&mut app, "second", Some(words()));
    app.lyrics.auto_override = Some(crate::state::AutoOverride {
        song_id: "second".into(),
        show: false,
    });
    tick(&mut app, now + REST * 2);
    assert!(!open(&app), "and it stays hidden once they land");
}

/// Switching lyrics off clears the sheet; its words still fade with the split.
#[test]
fn hiding_lyrics_fades_the_sheet_out() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.settings.lyrics_mode = LyricsMode::On;
    tick(&mut app, Instant::now());
    let _ = app.toggle_lyrics();
    assert_eq!(app.settings.lyrics_mode, LyricsMode::Off);
    assert!(app.lyrics.doc.lines.is_empty());
    let left = app
        .lyrics
        .outgoing
        .as_ref()
        .expect("the words on their way");
    assert_eq!(left.doc.lines.len(), 4);
    assert_eq!(u128::from(left.duration_ms), SPLIT_DURATION.as_millis());

    // On the cover there is no move to go with, and they go at once.
    let mut app = tv();
    app.settings.lyrics_mode = LyricsMode::On;
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    let _ = app.toggle_lyrics();
    assert!(app.lyrics.outgoing.is_none());
}

/// At a song change the old words go in a moment, however long the crossfade
/// is: two sheets on one another can't be read. The next song's come in where
/// they stood, and the first ones after a move with the move.
#[test]
fn a_song_change_swaps_the_words_gently() {
    let _guard = BarGuard::take();
    for crossfade in [true, false] {
        let mut app = tv();
        app.settings.crossfade_enabled = crossfade;
        app.settings.crossfade_duration_secs = 12;
        let now = Instant::now();
        assert_eq!(app.theater.split.sheet_arrival(now), 1.0, "the first");
        let _ = app.handle_playback_state_updated(super::lyrics::update_for("second", 0));
        let old = app
            .lyrics
            .outgoing
            .as_ref()
            .expect("the words on their way");
        assert_eq!(old.duration_ms, SHEET_OUT_MS, "crossfade {crossfade}");
        tick(&mut app, now);
        assert!(open(&app));
        plays(&mut app, "second", Some(words()));
        tick(&mut app, now);
        assert_eq!(app.theater.split.sheet_arrival(now), 0.0);
        assert!(app.theater_split_in_motion(now));
        assert_eq!(app.theater.split.sheet_arrival(now + REST), 1.0);
        assert_eq!(
            app.theater.split.words(now),
            1.0,
            "the old ones as they were"
        );
    }
}

/// The sung line stands out like a headline whatever the cover gave it.
#[test]
fn the_sung_line_stands_out() {
    let ground = theme::bg0_hard();
    for ink in [
        Color::from_rgb(0.45, 0.35, 0.55),
        Color::from_rgb(0.1, 0.1, 0.5),
        Color::from_rgb(0.5, 0.5, 0.5),
    ] {
        let out = theme::ink_that_stands_out(ink);
        let light = |c: Color| c.relative_luminance() + 0.05;
        let (a, b) = (light(out), light(ground));
        assert!(a.max(b) / a.min(b) >= 9.5, "{ink:?} gave {out:?}");
    }
}

// ── What sits where ────────────────────────────────────────────────────

/// Cover and words side by side inside the window, clear of each other, the
/// column wide enough for a line; `None` where there is no room.
#[test]
fn cover_and_words_share_the_window() {
    for (w, h) in [
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
        (1280.0, 720.0),
        (1920.0, 1200.0),
        (3440.0, 1440.0),
        (5120.0, 1440.0),
        (1512.0, 1080.0),
    ] {
        let places = split_places(Size::new(w, h)).unwrap_or_else(|| panic!("{w} x {h}"));
        let Rectangle { x, width, .. } = places.cover;
        assert!(x >= 0.0 && x + width < places.words.x, "{w} x {h}");
        assert!(places.words.x + places.words.width <= w, "{w} x {h}");
        assert!(places.words.width >= 0.8 * width, "{w} x {h}: {places:?}");
        let middle = places.cover.y + places.cover.height / 2.0;
        assert!((middle - h / 2.0).abs() <= 1.0);
        // The pair keeps to the middle on a very wide window.
        let right = w - places.words.x - places.words.width;
        assert!((x - right).abs() < 0.05 * w, "{w} x {h}: {x} / {right}");
    }
    for (w, h) in [
        (1000.0, 600.0),
        (1400.0, 1080.0),
        (1080.0, 1920.0),
        (1280.0, 600.0),
    ] {
        assert_eq!(split_places(Size::new(w, h)), None, "{w} x {h}");
    }
}

/// The card sits on the cover, never on the words, and is the one of a cover
/// that is on show whole: without its small copy. What belongs to the window
/// stays with the window.
#[test]
fn the_split_card_keeps_to_the_cover_and_the_rest_to_the_window() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let places = app.theater_split_places().expect("it splits");
    let split = app.theater_card().expect("a card");
    let rest = split.rest();
    assert!(rest.is_within(&places.cover), "{rest:?} on {places:?}");
    assert!(matches!(split.room, CardRoom::PlainCover(_)));
    let same_cover = CardRoom::Cover(split.area.size());
    assert!(card_size_in(split.room).width < card_size_in(same_cover).width);
    let icon = split.corner(0.0).expect("an icon");

    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    app.theater.split.snap(false, Instant::now());
    let whole = app.theater_card().expect("a card");
    assert_eq!(icon, whole.corner(0.0).expect("an icon"));
    assert_eq!(split.scale, whole.scale, "the same size on screen");
    let from_edge = |card: Rectangle| 1080.0 - card.y - card.height;
    assert!(from_edge(rest) > from_edge(whole.rest()));
    assert!(
        (split.toast_reserve(0.0) - whole.toast_reserve(0.0)).abs() < 1.0
            || split.toast_goes_under()
    );
}

/// A bottom band would cross the words: it plays on the cover while the
/// window is split, and nowhere while the cover moves.
#[test]
fn a_bottom_band_plays_on_the_cover_while_split() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.settings.visualization_mode = VisualizationMode::Bars;
    app.visualizer_config.write().bars.placement = VisualizerPlacement::BottomBand;
    let slots = |app: &Nokkvi| app.visualizer_slots(&app.visualizer_config.read());
    assert_eq!(slots(&app).bottom_band, None);
    assert_eq!(
        slots(&app).over_art,
        Some(crate::widgets::visualizer::VisualizationMode::Bars)
    );
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    assert_eq!(
        slots(&app).bottom_band,
        Some(crate::widgets::visualizer::VisualizationMode::Bars)
    );
}

// ── The move and the light ─────────────────────────────────────────────

/// It sets off slowly, the words follow the cover, and a turn halfway goes on
/// from where it is.
#[test]
fn the_cover_leads_and_the_words_follow() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    let split = &mut app.theater.split;
    split.snap(false, now);
    split.steer(true, now);
    let at = |part: f32| now + SPLIT_DURATION.mul_f32(part);
    assert!(split.progress(at(0.1)) < 0.01, "no jolt");
    assert_eq!(split.words(at(0.65)), 0.0, "the cover first");
    assert_eq!(split.words(at(1.2)), 1.0);
    assert!((split.progress(at(0.5)) - 0.5).abs() < 0.01);
    split.steer(false, at(0.5));
    assert!((split.progress(at(0.5)) - 0.5).abs() < 0.01, "no jump");
    assert_eq!(split.progress(at(1.5)), 0.0);
    assert!(!split.shows(at(1.5)));
    // Closing, the words are gone before the cover gets to them.
    split.snap(true, now);
    split.steer(false, now);
    assert_eq!(split.words(at(0.2)), 0.0);
    assert!(split.progress(at(0.2)) > 0.95);
}

/// The light runs with the music. Paused it comes to rest, asks for no frame
/// and stands still, and a long gap between two frames is no time passed.
#[test]
fn a_paused_split_wants_no_frames_and_its_light_stands_still() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let mut now = Instant::now();
    let step = Duration::from_millis(16);
    for _ in 0..60 {
        now += step;
        tick(&mut app, now);
    }
    assert!(app.theater_split_in_motion(now), "it drifts with the music");
    let before = app.theater.split.light_clock;
    tick(&mut app, now + Duration::from_secs(60));
    assert!(app.theater.split.light_clock - before < 0.2, "no leap");
    now += Duration::from_secs(60);

    app.playback.paused = true;
    for _ in 0..60 {
        now += step;
        tick(&mut app, now);
    }
    assert!(!app.theater_split_in_motion(now), "at rest");
    let still = app.theater.split.light_clock;
    tick(&mut app, now + step);
    assert_eq!(app.theater.split.light_clock, still);

    // Another cover's colors under a paused song still get their frames.
    app.dynamic_accent.shown_palette = Some(CoverPalette::single(AccentSeed::from_color(
        Color::from_rgb(0.9, 0.1, 0.1),
    )));
    assert!(app.theater_split_in_motion(now));
}

/// The light wears the cover's colors with both cover-color switches off, and
/// the theme keeps its own.
#[test]
fn the_split_keeps_a_palette_with_both_cover_switches_off() {
    let _guard = BarGuard::take();
    let palette = || {
        Some(CoverPalette::single(AccentSeed::from_color(
            Color::from_rgb(0.9, 0.1, 0.1),
        )))
    };
    let mut app = tv();
    app.settings.dynamic_accent = false;
    app.settings.dynamic_visualizer = false;
    let theme_ink = theme::accent();
    // The playing song's cover, read before.
    app.library.queue_songs = vec![make_queue_song("first", "T", "A", "Al")].into();
    let cover = iced::widget::image::Handle::from_bytes(vec![1, 2, 3]);
    let id = cover.id();
    app.artwork.album_art.put("album_first".to_string(), cover);
    app.dynamic_accent
        .seeds
        .put("album_first".to_string(), (id, palette()));
    let _ = app.dynamic_accent_tick();
    assert_eq!(app.dynamic_accent.shown_palette, palette(), "kept");
    assert_eq!(theme::accent(), theme_ink);
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    app.theater.split.snap(false, Instant::now());
    let _ = app.dynamic_accent_tick();
    assert_eq!(app.dynamic_accent.shown_palette, None, "let go with it");
}

/// Dark and pale enough to read on, whatever the cover; a black-and-white one
/// gives a light with no color in it; and no yellow turns to olive.
#[test]
fn the_light_is_a_ground_to_read_on() {
    let ink = Color::from_rgb(0.2, 0.7, 0.6);
    let covers = [
        Color::BLACK,
        Color::WHITE,
        Color::from_rgb(0.5, 0.5, 0.5),
        Color::from_rgb(1.0, 0.95, 0.1),
        Color::from_rgb(0.5, 0.75, 0.2),
        Color::from_rgb(0.1, 0.1, 1.0),
    ]
    .map(AccentSeed::from_color);
    for seed in covers {
        let palette = CoverPalette::single(seed);
        let night = light_colors(Some(&palette), ink, false);
        let day = light_colors(Some(&palette), ink, true);
        for field in [night.ground, night.field_a, night.field_b] {
            assert!(field.into_oklch().l < 0.40, "{seed:?}");
        }
        for field in [day.ground, day.field_a, day.field_b] {
            assert!(field.into_oklch().l > 0.80, "{seed:?}");
        }
        assert!(night.thread.into_oklch().l > 0.75, "{seed:?}");
        if seed.chroma < 0.01 {
            assert!(night.thread.into_oklch().c < 0.02, "{seed:?}");
        } else {
            let hue = night.field_a.into_oklch().h.to_degrees().rem_euclid(360.0);
            assert!(!(90.0..=128.0).contains(&hue), "{seed:?}: olive, {hue}");
        }
    }
}

/// Theater Mode's menu says where the lyrics go, and leaves out the fit of a
/// cover that has no window to fill.
#[test]
fn theaters_menu_lists_where_the_lyrics_go() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let menu = |app: &Nokkvi| {
        app.playing_panel_menu(PlayingSurface::Theater, false)
            .into_iter()
            .map(|entry| format!("{:?}", entry.message))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let split = menu(&app);
    assert!(split.contains("TheaterLyrics") && !split.contains("TheaterCoverFit"));
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    app.theater.split.snap(false, Instant::now());
    let whole = menu(&app);
    assert!(whole.contains("TheaterLyrics") && whole.contains("TheaterCoverFit"));
    app.settings.lyrics_mode = LyricsMode::Off;
    assert!(!menu(&app).contains("TheaterLyrics"), "no words to place");
}
