//! Theater Mode's split (`update/theater_split.rs`): when the cover moves over
//! for a song's words, what keeps it there, and what sits where.

use std::time::{Duration, Instant};

use iced::{Color, Point, Rectangle, Size, mouse};
use nokkvi_data::types::{
    lyrics::{LrcDocument, LrcLine},
    pane_layout::SHIPPED_LAYOUT,
    player_settings::{
        ArtworkCover, CoverPaneFit, LyricsMode, PlayerStyle, TheaterLyrics, VisualizationMode,
    },
    visualizer_config::VisualizerPlacement,
};

use super::{
    bar_over_cover::BarGuard,
    cover_card::card::card_app,
    drawn::{click_on, opens, right_click},
};
use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, Message, OpenMenu, TheaterMessage},
    state::{ChromeMotion, SHEET_OUT_MS, SLIDE_DURATION, SPLIT_DURATION},
    test_helpers::*,
    theme::{self, AccentSeed, CoverPalette},
    update::{
        layout::PlayingSurface,
        theater::tick,
        theater_split::{LOOKUP_HOLD, STOPPED_HOLD, light_colors, split_places},
    },
    widgets::{
        cover_card::{CardRoom, card_size_in},
        lyrics_viewport::SheetInk,
        player_bar::{PlayerBarMessage, player_bar_height},
        theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET},
    },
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
    theater_over(SHIPPED_LAYOUT, width, height)
}

/// [`theater`] entered from the layout `spec`.
fn theater_over(spec: &str, width: f32, height: f32) -> Nokkvi {
    theme::set_artwork_cover(ArtworkCover::Show);
    let mut app = card_app(View::Albums, spec, false);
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

/// The wait is each song's own: skipping on in the middle of one lookup leaves
/// the next song's its full time.
#[test]
fn every_song_gets_its_own_wait() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    plays(&mut app, "second", None);
    tick(&mut app, now);
    let later = now + LOOKUP_HOLD - Duration::from_secs(1);
    tick(&mut app, later);
    plays(&mut app, "third", None);
    tick(&mut app, later);
    tick(&mut app, now + LOOKUP_HOLD + Duration::from_secs(1));
    assert!(open(&app));
    tick(&mut app, later + LOOKUP_HOLD);
    assert!(!open(&app));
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
        assert_eq!(
            app.theater.split.sheet_arrival(Some("first"), now),
            1.0,
            "the first"
        );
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
        // They can land between two steps: no frame of them at full strength.
        let arrived =
            |app: &Nokkvi, at| app.theater.split.sheet_arrival(app.split_sheet_song(), at);
        assert_eq!(arrived(&app, now), 0.0, "before the step");
        tick(&mut app, now);
        assert_eq!(arrived(&app, now), 0.0);
        assert!(app.theater_split_in_motion(now));
        assert_eq!(arrived(&app, now + REST), 1.0);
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
        let out = theme::ink_that_stands_out(ink, theme::bg0_hard());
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

fn red() -> CoverPalette {
    CoverPalette::single(AccentSeed::from_color(Color::from_rgb(0.9, 0.1, 0.1)))
}

/// "first"'s cover is on hand and its colors were read before; both
/// cover-color switches are off.
fn known_cover(app: &mut Nokkvi) {
    app.settings.dynamic_accent = false;
    app.settings.dynamic_visualizer = false;
    // The playing song's cover, read before.
    app.library.queue_songs = vec![make_queue_song("first", "T", "A", "Al")].into();
    let cover = iced::widget::image::Handle::from_bytes(vec![1, 2, 3]);
    let id = cover.id();
    app.artwork.album_art.put("album_first".to_string(), cover);
    app.dynamic_accent
        .seeds
        .put("album_first".to_string(), (id, Some(red())));
}

/// The light wears the cover's colors with both cover-color switches off, and
/// the theme keeps its own.
#[test]
fn the_split_keeps_a_palette_with_both_cover_switches_off() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let theme_ink = theme::accent();
    known_cover(&mut app);
    let _ = app.dynamic_accent_tick();
    assert_eq!(app.dynamic_accent.shown_palette, Some(red()), "kept");
    assert_eq!(theme::accent(), theme_ink);
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    app.theater.split.snap(false, Instant::now());
    let _ = app.dynamic_accent_tick();
    assert_eq!(app.dynamic_accent.shown_palette, None, "let go with it");
}

/// Entering Theater Mode, the light opens in the cover's colors where they were
/// read before: it doesn't open in the theme's and turn.
#[test]
fn the_light_opens_in_the_covers_colors() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let _ = app.exit_theater();
    known_cover(&mut app);
    let _ = app.dynamic_accent_tick();
    assert_eq!(
        app.dynamic_accent.shown_palette, None,
        "outside, the theme's"
    );
    let _ = app.enter_theater();
    let split = &app.theater.split;
    assert_eq!(split.source.as_ref().unwrap().palette, Some(red()));
    assert!(!split.light_turning(split.drawn_at()));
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

/// The panel under the split draws no visualizer, but its menu is the whole
/// window's: it keeps MilkDrop's rows.
#[test]
fn milkdrops_rows_stay_on_the_split_windows_menu() {
    let _guard = BarGuard::take();
    let mut app = tv();
    milkdrop(&mut app);
    assert!(app.split_plays_visualizer());
    let menu = app.playing_panel_menu(PlayingSurface::Theater, false);
    assert!(
        menu.iter()
            .any(|entry| matches!(entry.message, Message::Milkdrop(_)))
    );
    app.settings.visualization_mode = VisualizationMode::Off;
    assert!(!app.split_plays_visualizer());
}

/// MilkDrop on, wherever this window draws it.
fn milkdrop(app: &mut Nokkvi) {
    app.visualizer = Some(crate::widgets::visualizer::Visualizer::new(
        192,
        app.visualizer_config.clone(),
        app.milkdrop.shared.clone(),
    ));
    app.settings.visualization_mode = VisualizationMode::Milkdrop;
}

/// The cover whole, its words on it, at rest.
fn whole(app: &mut Nokkvi) {
    app.settings.theater_lyrics = TheaterLyrics::OnCover;
    app.theater.split.snap(false, Instant::now());
}

/// Long enough ago for the player's slide to be over.
fn long_ago() -> Instant {
    Instant::now() - SLIDE_DURATION * 4
}

/// A right-click anywhere in Theater Mode opens its menu there, whatever the
/// window shows: beside a square cover as well as on it, and where the player
/// would be while it is out of sight.
#[tokio::test]
async fn a_right_click_anywhere_opens_theaters_menu() {
    let renderer = software_renderer().await;
    type Setup<'a> = &'a dyn Fn(&mut Nokkvi);
    let cases: [(&str, bool, Setup<'_>); 7] = [
        ("split", true, &|_| {}),
        ("player out of sight", true, &|app| {
            app.theater.chrome = ChromeMotion::Hidden {
                since: long_ago(),
                from: 0.0,
            };
        }),
        ("whole", false, &whole),
        ("cover hidden", false, &|_| {
            theme::set_artwork_cover(ArtworkCover::HideInTheater);
        }),
        ("radio", false, &seed_radio_playback),
        ("MilkDrop, split", true, &milkdrop),
        ("MilkDrop, whole", false, &|app| {
            whole(app);
            milkdrop(app);
        }),
    ];
    let mut wrong = Vec::new();
    for (name, split, setup) in cases {
        let mut app = tv();
        setup(&mut app);
        assert_eq!(app.theater_split_drawn(), split, "precondition: {name}");
        // Beside the player where it is up. A square cover is 420 to 1500.
        let mut points = vec![
            Point::new(960.0, 300.0),
            Point::new(1450.0, 540.0),
            Point::new(1700.0, 300.0),
            Point::new(60.0, 60.0),
            Point::new(300.0, 400.0),
            Point::new(1916.0, 4.0),
            Point::new(4.0, 1076.0),
        ];
        if !app.theater.chrome.is_shown() {
            let card = app.theater_card().expect("a card");
            points.push(card.rest().center());
            points.push(card.corner(0.0).expect("an icon").center());
        }
        for fit in CoverPaneFit::ALL {
            theme::set_theater_cover_fit(fit);
            for &at in &points {
                let sent = right_click(&app, at, &renderer);
                let expected = [opens(ContextMenuId::TheaterPanel, at)];
                if format!("{sent:?}") != format!("{expected:?}") {
                    wrong.push(format!("{name}, {fit:?}, {at:?}: {sent:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The player and the exit icon keep the right-click over them: the player has
/// a menu of its own and the icon none.
#[tokio::test]
async fn a_right_click_on_the_player_or_the_exit_icon_is_theirs() {
    let renderer = software_renderer().await;
    let menus = |sent: Vec<Message>| -> Vec<OpenMenu> {
        sent.into_iter()
            .filter_map(|message| match message {
                Message::SetOpenMenu(menu) => menu,
                _ => None,
            })
            .collect()
    };
    let window = Rectangle::with_size(Size::new(1920.0, 1080.0));
    for (style, split) in [
        (PlayerStyle::Card, true),
        (PlayerStyle::Card, false),
        (PlayerStyle::Bar, true),
        (PlayerStyle::Bar, false),
    ] {
        // No pane holds the player here, so the setting says which it is.
        let mut app = theater_over("row(60, main, lyrics)", 1920.0, 1080.0);
        app.settings.player_bar_card = style == PlayerStyle::Card;
        app.theater.chrome = ChromeMotion::Shown {
            since: long_ago(),
            from: 1.0,
        };
        if !split {
            whole(&mut app);
        }
        let (player, icon) = match app.theater_card() {
            Some(card) => (card.rest(), card.corner(0.0).expect("an icon")),
            None => {
                let bar = Rectangle {
                    y: window.height - player_bar_height(),
                    height: player_bar_height(),
                    ..window
                };
                let side = CORNER_BUTTON_SIZE;
                let corner = Point::new(
                    window.width - CORNER_INSET - side,
                    bar.y - CORNER_INSET - side,
                );
                (bar, Rectangle::new(corner, Size::new(side, side)))
            }
        };
        assert_eq!(
            app.theater_card().is_some(),
            style == PlayerStyle::Card,
            "precondition: the player is the {style:?}"
        );
        let on_player = [
            Point::new(player.x + 20.0, player.y + 8.0),
            player.center(),
            Point::new(
                player.x + player.width - 20.0,
                player.y + player.height - 8.0,
            ),
        ];
        for fit in CoverPaneFit::ALL {
            theme::set_theater_cover_fit(fit);
            let case = format!("{style:?}, split {split}, {fit:?}");
            for at in on_player {
                let sent = right_click(&app, at, &renderer);
                let [OpenMenu::Context { id, .. }] = &menus(sent)[..] else {
                    panic!("{case}, {at:?}: not one menu");
                };
                let of_the_player = matches!(
                    id,
                    ContextMenuId::CoverCard
                        | ContextMenuId::CoverCardSong
                        | ContextMenuId::PlayerBar
                        | ContextMenuId::Strip
                );
                assert!(of_the_player, "{case}, {at:?}: {id:?}");
            }
            let opened = menus(right_click(&app, icon.center(), &renderer));
            assert!(opened.is_empty(), "{case}: the icon opened {opened:?}");
            let sent = click_on(&app, icon.center(), &renderer);
            assert!(
                sent.iter()
                    .any(|m| matches!(m, Message::Theater(TheaterMessage::Exit))),
                "precondition: {case}: the icon stands there: {sent:?}"
            );
        }
    }
}

/// Theater Mode's menu open over the card: whatever part of it lies on the
/// seekbar, a click there never seeks (its title "Cover Fit" did), and only a
/// row closes it.
#[tokio::test]
async fn the_menu_over_the_card_keeps_a_click_from_the_seekbar() {
    let renderer = software_renderer().await;
    let mut app = tv();
    whole(&mut app);
    app.playback.playing = true;
    app.playback.duration = 200;
    app.theater.chrome = ChromeMotion::Shown {
        since: long_ago(),
        from: 1.0,
    };
    let size = Size::new(1920.0, 1080.0);
    let click = |app: &Nokkvi, at: Point| {
        let mut hand = Hand::new(&renderer, app.view(iced::window::Id::unique()), size);
        hand.gesture(&[
            (mouse::Event::ButtonPressed(mouse::Button::Left), at),
            (mouse::Event::ButtonReleased(mouse::Button::Left), at),
        ])
    };
    let seeks = |sent: &[Message]| {
        sent.iter()
            .any(|m| matches!(m, Message::PlayerBar(PlayerBarMessage::Seek(_))))
    };
    let rest = app.theater_card().expect("a card").rest();
    let seekbar = (0..rest.height as u16)
        .map(|down| Point::new(rest.center_x(), rest.y + f32::from(down)))
        .find(|at| seeks(&click(&app, *at)))
        .expect("precondition: a click on the card's seekbar seeks");
    let (mut quiet, mut picked) = (0, 0);
    // The menu from low down to high up, so each part of it passes the bar.
    for up in (5..200_u16).step_by(3) {
        app.open_menu = Some(OpenMenu::Context {
            id: ContextMenuId::TheaterPanel,
            position: Point::new(seekbar.x - 60.0, seekbar.y - f32::from(up)),
        });
        let sent = click(&app, seekbar);
        assert!(!seeks(&sent), "{up} px into the menu: {sent:?}");
        match sent.as_slice() {
            [] => quiet += 1,
            [_, Message::SetOpenMenu(None)] => picked += 1,
            _ => panic!("{up} px into the menu: {sent:?}"),
        }
    }
    assert!(
        quiet > 3 && picked > 3,
        "{quiet} between rows, {picked} rows"
    );
}

/// The last frame of a move draws it done, however the clock falls between a
/// step and the check for another: paused, no later frame would.
#[test]
fn a_move_is_drawn_to_its_end() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.playback.paused = true;
    let now = Instant::now();
    app.theater.split.snap(false, now);
    app.theater.split.steer(true, now);
    let nearly = now + SPLIT_DURATION - Duration::from_millis(5);
    tick(&mut app, nearly);
    let after = now + REST;
    assert!(
        app.theater_split_in_motion(after),
        "the end is not drawn yet"
    );
    tick(&mut app, after);
    let split = &app.theater.split;
    assert_eq!(split.progress(split.drawn_at()), 1.0);
}

/// The window's frames follow the split: none at rest and paused, and one as
/// soon as something is due, though nothing plays to bring it.
#[test]
fn the_window_gets_the_splits_frames() {
    let _guard = BarGuard::take();
    let rested = |spoil: fn(&mut Nokkvi)| {
        let mut app = tv();
        app.settings.theater_controls =
            nokkvi_data::types::player_settings::TheaterControls::AlwaysHidden;
        app.playback.paused = true;
        // `frames_wanted` reads the real clock: the steps end before it.
        let start = Instant::now()
            .checked_sub(Duration::from_secs(3))
            .expect("the machine is up longer than that");
        app.snap_theater_split(start);
        for step in 0..90 {
            let at = start + Duration::from_millis(16 * step);
            let _ = crate::update::frame::handle_frame_tick(&mut app, at);
        }
        app.theater.chrome = crate::state::ChromeMotion::Hidden {
            since: start.checked_sub(REST).unwrap_or(start),
            from: 1.0,
        };
        assert!(
            !app.theater_split_in_motion(Instant::now()),
            "the split rests"
        );
        assert!(!app.frames_wanted(), "at rest");
        spoil(&mut app);
        app.frames_wanted()
    };
    assert!(!rested(|_| ()));
    assert!(
        rested(|app| app.settings.theater_lyrics = TheaterLyrics::OnCover),
        "a move back is due"
    );
    assert!(rested(|app| plays(app, "second", None)), "a wait begins");
    // Landed between two steps, the new words are not drawn yet.
    let _ = rested(|app| {
        plays(app, "second", Some(words()));
        assert!(app.theater_split_in_motion(Instant::now()), "words land");
    });
    assert!(
        rested(|app| (app.playback.playing, app.playback.paused) = (false, false)),
        "a stop's wait begins"
    );
}

/// A wait that ran out closes the split though nothing plays any more: the
/// check for a frame has to see it is due.
#[test]
fn a_wait_that_ran_out_is_due_a_frame() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let mut now = Instant::now();
    app.playback.playing = false;
    for _ in 0..60 {
        now += Duration::from_millis(16);
        tick(&mut app, now);
    }
    assert!(!app.theater_split_in_motion(now), "waiting, at rest");
    assert!(app.theater_split_in_motion(now + STOPPED_HOLD));
}

/// Every layer of the split starts at the window's corner, whatever stood in
/// its place before. A `Stack` places none of its layers, so one that took over
/// a node of the player's column stayed where the player had been, and the
/// cover under it showed (MilkDrop on, entering Theater Mode).
#[tokio::test]
async fn no_layer_keeps_the_place_of_what_stood_there_before() {
    use iced::{
        Vector,
        advanced::{Widget, layout::Limits, widget::Tree},
    };

    fn misplace(tree: &mut Tree) {
        tree.translation = Vector::new(0.0, 700.0);
        tree.children.iter_mut().for_each(misplace);
    }
    /// The layers as large as the window that are not at its corner.
    fn astray(tree: &Tree, window: Size, at: Vector) -> usize {
        let at = at + tree.translation;
        let here = usize::from(tree.size == window && at != Vector::ZERO);
        here + tree
            .children
            .iter()
            .map(|child| astray(child, window, at))
            .sum::<usize>()
    }

    let _guard = BarGuard::take();
    let renderer = software_renderer().await;
    let mut app = tv();
    app.visualizer = Some(crate::widgets::visualizer::Visualizer::new(
        192,
        app.visualizer_config.clone(),
        app.milkdrop.shared.clone(),
    ));
    let window = Size::new(1920.0, 1080.0);
    for mode in [VisualizationMode::Off, VisualizationMode::Milkdrop] {
        app.settings.visualization_mode = mode;
        let mut layer = app.theater_layer();
        let mut tree = Tree::new(&layer);
        tree.diff(&mut layer);
        misplace(&mut tree);
        layer.layout(&mut tree, &renderer, &Limits::new(Size::ZERO, window));
        assert_eq!(astray(&tree, window, Vector::ZERO), 0, "{mode:?}");
    }
}

/// Coming back to Theater Mode on another song, the window opens on it at rest:
/// its words don't come in, and the light turns from no earlier cover's colors.
#[test]
fn coming_back_on_another_song_opens_at_rest() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let now = Instant::now();
    tick(&mut app, now);
    let _ = app.exit_theater();
    plays(&mut app, "second", Some(words()));
    let _ = app.enter_theater();
    let split = &app.theater.split;
    let at = split.drawn_at();
    assert_eq!(split.sheet_arrival(app.split_sheet_song(), at), 1.0);
    assert!(!split.turning(at) && !split.light_turning(at));
}

/// Over MilkDrop the words are pale on dark under a light theme too: its
/// presets are dark, and a pale clearing stood on them like a board.
#[test]
fn words_over_milkdrop_are_pale_on_dark() {
    let _guard = BarGuard::take();
    let was_light = theme::is_light_mode();
    let app = tv();
    let pale = |ink: SheetInk| {
        let light = |c: Color| c.r + c.g + c.b;
        light(ink.text) > light(ink.halo) && light(ink.sung) > light(ink.halo)
    };
    for light in [false, true] {
        theme::set_light_mode(light);
        assert!(pale(app.split_ink(true)), "light theme {light}");
        assert_eq!(pale(app.split_ink(false)), !light, "on the split's light");
        let ink = app.split_ink(true);
        assert!(theme::contrast_ratio(ink.sung, ink.halo) > 7.0);
    }
    theme::set_light_mode(was_light);
}
