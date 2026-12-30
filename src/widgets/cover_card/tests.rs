//! The card widget's tests: its sizes, steps and place on a cover and in a
//! pane, the fade and the ink, and the card laid out on the software renderer
//! (`on_screen`: the wheel, the heart, a drag across a step).

use iced::Point;
use nokkvi_data::types::player_settings::RoundedMode;

use super::*;
use crate::theme::RoundedModeGuard;

const TINTED: CoverCardSurface = CoverCardSurface::Tinted;

/// The card with no mode key.
const NO_KEYS: CoverCardKeys = CoverCardKeys::None;

/// What that card has besides its controls.
const DOTS_ALONE: Extras = Extras {
    keys: false,
    dots: true,
    app_menu: false,
};
/// All of them, on a card with room for shuffle and repeat.
const ALL_KEYS: Extras = Extras {
    keys: true,
    dots: false,
    app_menu: false,
};
/// Only Active.
const KEYS_AND_DOTS: Extras = Extras {
    dots: true,
    ..ALL_KEYS
};

/// Every room the card is drawn in, over covers and in panes.
fn rooms() -> impl Iterator<Item = CardRoom> {
    let covers = (260..1200).flat_map(|width| {
        [160.0, 200.0, 712.0].map(|height| CardRoom::Cover(Size::new(width as f32, height)))
    });
    let panes = (228..1300).step_by(3).flat_map(|width| {
        [132.0, 150.0, 172.0, 300.0, 640.0, 1100.0]
            .map(|height| super::in_pane(Size::new(width as f32, height)).0)
    });
    covers.chain(panes)
}

/// What the mode keys take of the rows in `room`, at their fullest.
fn widest_keys(body: &Body, extras: Extras) -> f32 {
    match key_spot(body, extras) {
        KeySpot::Beside => keys_width(2),
        KeySpot::Nowhere | KeySpot::UnderStars | KeySpot::Row => 0.0,
    }
}

impl CardRoom {
    /// A wide pane, at the card's own size.
    const fn pane(size: Size) -> Self {
        Self::Pane {
            size,
            form: PaneForm::Beside,
        }
    }

    const fn size(self) -> Size {
        match self {
            Self::Cover(size) | Self::PlainCover(size) | Self::Pane { size, .. } => size,
        }
    }
}

/// What a pane with no other pane beside it leaves its card.
fn inside_margin(pane: Size) -> Size {
    Size::new(
        pane.width - 2.0 * PANE_MARGIN,
        pane.height - 2.0 * PANE_MARGIN,
    )
}

/// The card in a pane with no other pane beside it.
fn in_pane(pane: Size) -> (CardRoom, f32) {
    super::in_pane(inside_margin(pane))
}

fn square(side: f32) -> Size {
    Size::new(side, side)
}

/// A card pane takes the steps of the cover a card that wide sits on,
/// whose margin is held between its bounds: a 330 px card sits on a 362
/// px cover (16 px each side), so shuffle and repeat stay on its row as
/// they do there.
#[test]
fn a_card_pane_takes_the_steps_of_the_cover_its_card_would_sit_on() {
    for card in [
        228.0, 300.0, 330.0, 367.0, 368.0, 404.8, 500.0, 736.0, 800.0,
    ] {
        let cover = CardRoom::pane(Size::new(card, 300.0)).cover_width();
        let back = cover - 2.0 * card_margin(cover);
        assert!(
            (back - card).abs() < 0.01,
            "{card} px card: {cover} px cover"
        );
    }
    let steps = |room: CardRoom| (room.narrow(), room.compact(), room.padding());
    assert_eq!(
        steps(CardRoom::pane(Size::new(330.0, 300.0))),
        steps(CardRoom::Cover(Size::new(362.0, 300.0)))
    );
}

/// Card Corners: Match App rounds the card and its small cover only where the
/// whole app is round (Player Only rounds just the controls on it), Square
/// and Round hold in every mode. The controls follow Rounded Corners alone.
#[test]
fn the_cards_corners_follow_the_app_or_their_own_setting() {
    use CoverCardCorners::{MatchApp, Round, Square};
    let _guard = theme::THEME_MODE_LOCK.lock();
    let round = |radius: iced::border::Radius| radius != 0.0.into();
    for (mode, matching, controls) in [
        (RoundedMode::Off, false, false),
        (RoundedMode::PlayerOnly, false, true),
        (RoundedMode::On, true, true),
    ] {
        let _mode = RoundedModeGuard::set(mode);
        for (corners, want) in [(MatchApp, matching), (Square, false), (Round, true)] {
            assert_eq!(
                (round(card_radius(corners)), round(tile_radius(corners))),
                (want, want),
                "{mode:?}, {corners:?}: the card and its cover"
            );
        }
        assert_eq!(
            round(theme::ui_radius_pill_player()),
            controls,
            "{mode:?}: its controls"
        );
    }
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    assert_eq!(card_radius(MatchApp), theme::ui_radius_lg());
    assert_eq!(card_radius(Round), theme::ui_radius_lg());
    assert_eq!(tile_radius(MatchApp), theme::ui_radius_md());
    assert_eq!(tile_radius(Round), theme::ui_radius_md());
}

/// The song row is as tall as its two lines: a marquee clips to the height
/// it is given, so a row short of them cut the tails off the artist's g, p
/// and y on the compact card (36 px for 39 px of text).
#[test]
fn the_song_row_holds_both_its_lines() {
    let line = |size: f32| theme::UI_LINE_HEIGHT.to_absolute(iced::Pixels(size)).0;
    for m in [Metrics::FULL, Metrics::COMPACT] {
        let lines = line(m.title) + SONG_LINES_GAP + line(SUBTITLE_SIZE);
        assert!(
            m.song_row >= lines,
            "a {} px song row for {lines} px of text",
            m.song_row
        );
    }
}

#[test]
fn the_side_margin_and_the_gutter_follow_the_cover() {
    assert_eq!(card_margin(300.0), 16.0);
    assert_eq!(card_margin(600.0), 24.0);
    assert_eq!(card_margin(1200.0), 32.0);
    assert_eq!(card_gutter(square(300.0)), 16.0);
    assert!((card_gutter(square(712.0)) - 35.6).abs() < 0.01);
    assert_eq!(card_gutter(square(1200.0)), 40.0);
}

/// A strip of a cover along the window's bottom (1587 x 160 on the
/// owner's 712 px window) takes the compact rows and the tight padding,
/// and gutters cut to what is left: the card sits on it rather than
/// floating over it and the list above.
#[test]
fn a_short_wide_cover_takes_the_compact_card_with_tighter_gutters() {
    let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
    assert!(card_fits(strip.size()));
    assert_eq!(card_size(strip.size()).height, 132.0);
    assert_eq!(card_size(strip.size()).width, CARD_MAX_WIDTH);
    let card = card_rect(strip, CoverCardPosition::Bottom);
    assert!((card.y - (strip.y + 14.0)).abs() < 0.01, "{card:?}");
    assert!(card.y + card.height <= strip.y + strip.height);
    // Shorter than the compact card and the least gutters: no room.
    assert!(!card_fits(Size::new(
        1587.0,
        132.0 + 2.0 * CARD_MIN_GUTTER - 1.0
    )));
    // A tall cover keeps the full card and its usual gutter.
    assert_eq!(card_size(Size::new(1587.0, 712.0)).height, 172.0);
    assert_eq!(card_gutter(Size::new(1587.0, 712.0)), 40.0);
}

/// On the owner's 712 px cover the card is the mock-up's: 616 x 172 with a
/// 140 px cover as tall as the rows.
#[test]
fn the_card_has_a_small_cover_as_tall_as_its_rows() {
    let cover = square(712.0);
    let body = card_body(CardRoom::Cover(cover));
    assert_eq!(card_size(cover), Size::new(616.0, 172.0));
    assert_eq!(body.tile, Some(Tile::beside(140.0)));
    assert_eq!(body.slider, Some(VOLUME_LENGTH));
}

/// The small cover gives way before the controls do: under 598 px the
/// volume keeps its icon alone, under 498 px the small cover goes and the
/// slider is back, and under 440 px the card is the compact one.
#[test]
fn the_small_cover_gives_way_before_the_controls_do() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    let at = |width: f32| {
        let body = card_body(CardRoom::Cover(square(width)));
        (body.tile.is_some(), body.slider.is_some())
    };
    let steps = [598.0, 597.0, 498.0, 497.0, 440.0, 439.0].map(at);
    assert_eq!(
        steps,
        [
            (true, true),
            (true, false),
            (true, false),
            (false, true),
            (false, true),
            (false, false),
        ]
    );
    assert_eq!(card_size(square(439.0)).height, 140.0);
}

/// At every width each side of the transport has room for what it holds,
/// so nothing runs into the transport or the small cover, and stays clear
/// of the transport, which at the last width of a step read as one row of
/// buttons with repeat in it.
#[test]
fn the_transport_row_always_fits_the_rows() {
    for width in 260..1200 {
        for height in [160.0, 200.0, 712.0] {
            let cover = Size::new(width as f32, height);
            let body = card_body(CardRoom::Cover(cover));
            let room = Body::rows_width(body.width, body.padding, body.beside());
            let modes = if CardRoom::Cover(cover).narrow() {
                0.0
            } else {
                MODES_SIDE
            };
            let side = body.slider.map_or(SMALL_BUTTON, volume_side).max(modes);
            let m = body.m;
            let transport = 2.0 * m.skip + m.play + 2.0 * TRANSPORT_GAP;
            let clear = (room - transport) / 2.0 - side;
            assert!(clear >= 12.0, "{cover:?}: {clear} clear of {body:?}");
        }
    }
}

/// In a pane of its own the card fills it, and grows with it while every
/// control and the small cover keep their room; a pane smaller than the
/// full card takes the steps a cover's width takes.
#[test]
fn a_card_in_a_pane_fills_it_and_grows_with_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    for width in ((PANE_MIN_CARD.width + 2.0 * PANE_MARGIN) as u32..1900).step_by(7) {
        for height in [
            PANE_MIN_CARD.height + 2.0 * PANE_MARGIN,
            158.0,
            172.0,
            300.0,
            420.0,
            600.0,
            900.0,
            1400.0,
        ] {
            let pane = Size::new(width as f32, height);
            let (room, scale) = in_pane(pane);
            assert!((1.0..=2.0).contains(&scale));
            let own = room.size();
            let inside = inside_margin(pane);
            assert!((own.width * scale - inside.width).abs() < 0.01);
            assert!((own.height * scale - inside.height).abs() < 0.01);
            let body = card_body(room);
            assert_eq!(body.width, own.width, "{pane:?}");
            let group = body.group_height();
            assert!(
                group + 2.0 * body.padding <= own.height + 0.01,
                "{pane:?}: {body:?}"
            );
            if scale > 1.0 {
                assert!(body.slider.is_some() && body.tile.is_some(), "{pane:?}");
            }
        }
    }
    // The narrowest pane with every control beside the small cover: a hair
    // narrower and one goes (or the cover moves above).
    let full = card_body(CardRoom::pane(Size::new(PANE_FULL_WIDTH, 172.0)));
    let narrower = card_body(CardRoom::pane(Size::new(PANE_FULL_WIDTH - 1.0, 172.0)));
    assert_eq!(
        (full.tile, full.slider),
        (Some(Tile::beside(140.0)), Some(VOLUME_LENGTH))
    );
    assert_eq!(narrower.slider, None);
    assert_eq!(PANE_MIN_CARD.height, Metrics::COMPACT.height(TIGHT_PADDING));
    assert_eq!(
        PANE_MIN_CARD.width,
        card_size(square(260.0)).width,
        "the card on the narrowest cover"
    );
}

/// The narrowest stacked card with every control is just over the card on a
/// [`COMPACT_COVER_WIDTH`] cover, so it takes that cover's steps, not the
/// compact ones under it.
#[test]
fn the_full_stacked_card_is_just_over_the_card_on_the_compact_step() {
    let on_cover = card_size(Size::new(COMPACT_COVER_WIDTH, 712.0)).width;
    assert!(
        on_cover < PANE_STACKED_WIDTH && PANE_STACKED_WIDTH - on_cover < 2.0,
        "{on_cover}"
    );
    let full = CardRoom::Pane {
        size: Size::new(PANE_STACKED_WIDTH, 712.0),
        form: PaneForm::Stacked,
    };
    assert!(!full.compact());
    let body = card_body(full);
    assert!(body.slider.is_some() && body.tile.is_some_and(|tile| tile.above));
}

/// A card pane with no pane beside it leaves the slot list's row inset around
/// the card on every side (the owner: a card hugging the window's edges over
/// the Queue "looks funny" beside its inset rows), in either corner mode,
/// and the rows it reports for the toasts sit on the card.
#[test]
fn a_card_pane_leaves_the_rows_inset_around_the_card() {
    assert_eq!(PANE_MARGIN, widgets::slot_list::SLOT_CARD_INSET);
    for pane in [
        Size::new(587.0, 158.0),
        Size::new(1587.0, 300.0),
        Size::new(346.0, 668.0),
    ] {
        let (room, scale) = in_pane(pane);
        let drawn = room.size() * scale;
        assert!(
            (pane.width - drawn.width - 2.0 * PANE_MARGIN).abs() < 0.01,
            "{pane:?}"
        );
        assert!(
            (pane.height - drawn.height - 2.0 * PANE_MARGIN).abs() < 0.01,
            "{pane:?}"
        );
        let rows = rows_in_pane(inside_margin(pane));
        let (top, height) = (rows.spare + rows.padding, rows.height);
        assert!(
            top >= 0.0 && top + height <= drawn.height + 0.01,
            "{pane:?}"
        );
    }
}

/// A docked card takes the band `4 + card + 3`, and stands in it where a pane
/// as tall as the card has it: the gap on the page's side, whichever edge the
/// dock is on, and the pane's margin on the others.
#[test]
fn a_docked_card_keeps_the_gap_on_the_pages_side() {
    use nokkvi_data::types::pane_layout::ChromeEdge;
    assert_eq!(DOCK_BAND, 139.0);
    assert_eq!(dock_band(72.0), 79.0);
    assert_eq!(DOCK_GAP, crate::state::PANE_SPACING);
    let band = |y| Rectangle::new(Point::new(60.0, y), Size::new(564.0, DOCK_BAND));
    for (edge, y, top) in [
        (ChromeEdge::Bottom, 861.0, 865.0),
        (ChromeEdge::Top, 0.0, 3.0),
    ] {
        let card = docked_in(band(y), edge);
        assert_eq!((card.x, card.width), (63.0, 558.0), "{edge:?}");
        assert_eq!((card.y, card.height), (top, 132.0), "{edge:?}");
    }
}

/// A pane with room for the full rows and the small cover draws them at every
/// size over that: the scale it is drawn at divides its size back, and a
/// thousandth of a pixel lost there turned the card compact at a few heights
/// on the way (190 to 193 px at 1274 px wide), so it blinked small and back
/// under a dragged divider.
#[test]
fn a_card_pane_with_room_for_the_full_card_never_blinks_compact() {
    // The pane is the card and its margins.
    let margins = 2 * PANE_MARGIN as u16;
    for width in (PANE_FULL_WIDTH as u16 + margins..1900).step_by(7) {
        for height in 172 + margins..width.min(400) {
            let (room, _) = in_pane(Size::new(f32::from(width), f32::from(height)));
            let body = card_body(room);
            // The wide card's padding is the tight one at every height.
            assert!(
                body.columns.is_some() || body.padding == PADDING,
                "{width} x {height}"
            );
            assert_ne!(body.m, Metrics::COMPACT, "{width} x {height}");
            assert!(body.tile.is_some(), "{width} x {height}");
            assert!(body.slider.is_some(), "{width} x {height}");
        }
    }
}

/// The empty space above a pane's rows starts at 0 on the least card, whose
/// rows fill it, and grows with the pane a little at a time: what rides on
/// the card never jumps while the pane's divider is dragged.
#[test]
fn the_space_above_a_panes_rows_grows_from_none() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The wide card is drawn larger first, so it fills a little more.
    for (width, more) in [(300.0, 8.0), (558.0, 8.0), (1274.0, 24.0)] {
        let spare = |height: f32| rows_in_pane(Size::new(width, height)).spare;
        let least = PANE_MIN_CARD.height;
        assert_eq!(spare(least), 0.0, "{width}");
        assert!(spare(least + 1.0) <= 1.0, "{width}");
        assert!(spare(least + more) > 0.0, "{width}");
    }
}

/// A tall pane stacks the card: the cover above the rows, as wide
/// as they are while the pane's height allows, the two centred together.
/// A wide pane keeps it beside them, and a pane with room for neither has
/// no small cover.
#[test]
fn a_tall_pane_puts_the_small_cover_above_the_rows() {
    let body = |width, height| {
        let (room, _) = in_pane(Size::new(width, height));
        card_body(room)
    };
    // The owner's window split in four: the tall pane was an empty strip
    // with the rows in its middle.
    let tall = body(346.0, 668.0);
    let inside = inside_margin(Size::new(346.0, 668.0)).width;
    assert_eq!(tall.tile, Some(Tile::above(inside - 2.0 * TIGHT_PADDING)));
    // Shorter: the cover takes what the rows leave.
    let squat = body(420.0, 420.0);
    let inside = inside_margin(Size::new(420.0, 420.0)).height;
    let side = inside - 2.0 * PADDING - TILE_GAP - squat.m.rows_height();
    assert_eq!(squat.tile, Some(Tile::above(side)));
    assert!(squat.slider.is_some(), "no control goes for the cover");
    // Too short for a cover as tall as the rows: the card beside them.
    assert_eq!(body(346.0, 200.0).tile, None);
    // A card with every control and the cover beside them fits: wide.
    for (width, height) in [
        (1200.0, 172.0 + 2.0 * PANE_MARGIN),
        (700.0, 668.0),
        (PANE_FULL_WIDTH + 2.0 * PANE_MARGIN, 500.0),
    ] {
        let tile = body(width, height).tile.expect("a small cover");
        assert!(!tile.above, "{width} x {height}");
    }
    // ... unless the pane is at least as tall as it is wide, where the
    // card would be a strip across its middle (553 x 668 was, beside a
    // 538 px pane that stacked with a cover four times its size).
    for (width, height) in [(640.0, 1300.0), (553.0, 668.0), (668.0, 668.0)] {
        let tile = body(width, height).tile.expect("a small cover");
        assert!(tile.above, "{width} x {height}");
    }
}

/// The quality line stands between repeat and previous, 12 px clear of each,
/// and only where the codec fits there whole: not on the owner's card pane or
/// the Gallery's, whose controls take the width. A wider card adds the bitrate
/// and then the badge, by its width alone.
#[test]
fn the_quality_line_grows_with_the_card() {
    use quality::Shows;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    let holds = Holds {
        stars: true,
        song: true,
        extras: ALL_KEYS,
        small_keys: false,
    };
    let shows = |width: f32| {
        let (room, _) = in_pane_with(Size::new(width, 132.0), false);
        let body = card_body(room);
        let seats = Seats::new(&body, room.group_top(&body), holds, 0.0);
        if body.columns.is_none() && seats.quality.width > 0.0 {
            let repeat = Body::rows_inset(body.padding) + MODES_SIDE;
            assert!(seats.quality.x >= repeat + SIDE_CLEAR, "{width}");
            let end = seats.quality.x + seats.quality.width;
            assert!(end + SIDE_CLEAR <= seats.transport.x + 0.01, "{width}");
        }
        Shows::in_room(seats.quality.width)
    };
    for width in [228.0, 330.0, 510.0, 558.0] {
        assert_eq!(shows(width), None, "{width}");
    }
    assert!(shows(754.0) >= Some(Shows::Codec));
    assert_eq!(shows(994.0), Some(Shows::All));
    let mut last = None;
    for width in 558..1140_u16 {
        let now = shows(f32::from(width));
        assert!(now >= last, "{width}: {last:?} to {now:?}");
        last = now;
    }
    // The wide card always has the first two.
    for width in 1140..2600_u16 {
        assert!(
            shows(f32::from(width)) >= Some(Shows::CodecAndRate),
            "{width}"
        );
    }
    assert_eq!(shows(1274.0), Some(Shows::All), "a 1280 px window");
}

/// The wide card's columns at the widths it was drawn for: a third of the
/// card in the middle, 360 to 860 px of it, and as much at either side.
#[test]
fn the_wide_card_stands_in_three_columns() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let columns = |width: f32| {
        let (room, scale) = in_pane_with(Size::new(width, 132.0), false);
        assert_eq!(scale, 1.0, "{width}");
        let body = card_body(room);
        assert_eq!(body.tile, Some(Tile::beside(108.0)), "{width}");
        let columns = body.columns.expect("the wide form");
        (columns.side.round(), columns.middle.round())
    };
    // The card in a window of 1146, 1280, 1850 and 2560 px.
    assert_eq!(columns(1140.0), (344.0, 380.0));
    assert_eq!(columns(1274.0), (389.0, 425.0));
    assert_eq!(columns(1844.0), (579.0, 615.0));
    assert_eq!(columns(2554.0), (815.0, 851.0));
    assert_eq!(columns(3440.0).1, 860.0);
}

/// The wide card starts where its right column holds all eight mode keys, the
/// app menu beside them where the card carries it, and draws them as large as
/// its other buttons once they fit so.
#[test]
fn the_wide_card_starts_where_its_keys_fit() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for (app_menu, step, larger) in [(false, 1140.0, 1236.0), (true, 1236.0, 1332.0)] {
        assert_eq!(wide_step(app_menu), step);
        let key = |width: f32| {
            let (room, _) = in_pane_with(Size::new(width, 132.0), app_menu);
            let body = card_body(room);
            body.columns.map(|columns| columns.key(app_menu))
        };
        assert_eq!(key(step - 1.0), None, "{app_menu}: the tall card");
        assert_eq!(key(step), Some(24.0), "{app_menu}");
        assert_eq!(key(larger - 1.0), Some(24.0), "{app_menu}");
        assert_eq!(key(larger), Some(28.0), "{app_menu}");
    }
}

/// A pane pulled taller keeps its three columns until the rows would be drawn
/// larger there, changes once, and its text is the same size on both sides of
/// that change. (By the scaled width a 1844 px pane went back to rows wherever
/// its scale passed 1.6.)
#[test]
fn a_wide_pane_pulled_taller_changes_its_card_once() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for width in [1140.0, 1274.0, 1500.0, 1844.0] {
        let mut last: Option<(PaneForm, f32)> = None;
        let mut changes = 0;
        for height in 132..700_u16 {
            let (room, scale) = in_pane_with(Size::new(width, f32::from(height)), false);
            let CardRoom::Pane { form, .. } = room else {
                unreachable!("a pane")
            };
            if let Some((before, size)) = last {
                assert!(scale >= size, "{width} x {height} draws smaller");
                if before != form {
                    changes += 1;
                    assert!(scale - size < 0.02, "{width} x {height}: {size} to {scale}");
                }
            }
            last = Some((form, scale));
        }
        assert_eq!(changes, 1, "{width}");
        assert_eq!(last.map(|(form, _)| form), Some(PaneForm::Beside));
    }
}

/// Nothing on the wide card touches anything else, at any width, with every
/// mode key there, the app menu and the three dots after them: eight keys and
/// the dots take 21 px more than the right column has on the narrowest one,
/// from the gap before it.
#[test]
fn nothing_on_the_wide_card_overlaps() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let holds = |extras| Holds {
        stars: true,
        song: true,
        extras,
        small_keys: false,
    };
    for mode in [RoundedMode::On, RoundedMode::Off] {
        let _mode = RoundedModeGuard::set(mode);
        for (dots, app_menu) in [(false, false), (true, false), (false, true), (true, true)] {
            for width in (wide_step(app_menu) as u16..3000).step_by(7) {
                let (room, _) = in_pane_with(Size::new(f32::from(width), 132.0), app_menu);
                let body = card_body(room);
                let extras = Extras {
                    keys: true,
                    dots,
                    app_menu,
                };
                let seats = Seats::new(&body, room.group_top(&body), holds(extras), 0.0);
                let toggle = |x| Rectangle {
                    x,
                    width: SMALL_BUTTON,
                    ..seats.modes
                };
                let cover = Rectangle::new(
                    Point::new(body.width - 120.0, 12.0),
                    Size::new(108.0, 108.0),
                );
                let parts = [
                    ("song", seats.song),
                    ("stars", seats.stars),
                    ("heart", seats.heart),
                    ("seek", seats.seek),
                    ("shuffle", toggle(seats.modes.x)),
                    (
                        "repeat",
                        toggle(seats.modes.x + seats.modes.width - SMALL_BUTTON),
                    ),
                    ("transport", seats.transport),
                    ("keys", seats.key_row),
                    ("app menu", seats.app_menu),
                    ("dots", seats.dots),
                    ("volume", seats.volume),
                    ("cover", cover),
                ];
                let card = Rectangle::with_size(Size::new(body.width, 132.0));
                for (n, (name, at)) in parts.iter().enumerate() {
                    if at.width == 0.0 {
                        continue;
                    }
                    let inside = card.intersection(at).unwrap_or_default();
                    assert!(
                        (inside.width - at.width).abs() < 0.01
                            && (inside.height - at.height).abs() < 0.01,
                        "{name} at {width}: {at:?}"
                    );
                    for (other, beside) in &parts[n + 1..] {
                        assert!(
                            beside.width == 0.0 || at.intersection(beside).is_none(),
                            "{name} and {other} at {width}: {at:?} {beside:?}"
                        );
                    }
                }
            }
        }
    }
}

/// The room of a card `width` wide in a low window, the app menu on it or not.
fn short_room(width: f32, app_menu: bool) -> CardRoom {
    in_pane_with(Size::new(width, SHORT_CARD), app_menu).0
}

/// Under the least tall card's height a pane has the short one, at any
/// height there and at the size its text has on the tall card or larger; from
/// that height on it never has.
#[test]
fn a_pane_lower_than_the_tall_card_has_the_short_one() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    assert_eq!(SHORT_CARD, 72.0);
    assert_eq!(SHORT_DOCK_BAND, 79.0);
    for width in (228..2600_u16).step_by(41) {
        for height in 72..200_u16 {
            let pane = Size::new(f32::from(width), f32::from(height));
            let (room, scale) = in_pane_with(pane, false);
            let CardRoom::Pane { size, form } = room else {
                unreachable!("a pane")
            };
            let short = matches!(form, PaneForm::Short(_) | PaneForm::ShortWide);
            assert_eq!(short, height < 132, "{pane:?}: {form:?}");
            assert!(scale >= 1.0, "{pane:?}");
            assert_eq!(
                room.wide(),
                short && width >= 1140 || form == PaneForm::Wide
            );
            let body = card_body(room);
            let drawn = body.group_height() + 2.0 * body.inset;
            assert!(size.height + 0.01 >= drawn, "{pane:?} is cut to {size:?}");
        }
    }
}

/// What the short card's line holds at each width it was drawn for, and how
/// much title it leaves. By the width and the app menu alone.
#[test]
fn the_short_card_grows_a_part_at_a_time() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let line = |width: f32, app_menu| short_room(width, app_menu).short();
    for (width, holds) in [
        (228.0, ShortLine::Least),
        (383.0, ShortLine::Least),
        (384.0, ShortLine::Heart),
        (404.0, ShortLine::Heart),
        (405.0, ShortLine::Cover),
        (589.0, ShortLine::Cover),
        (590.0, ShortLine::Volume),
        (689.0, ShortLine::Volume),
        (690.0, ShortLine::Centred),
        (769.0, ShortLine::Centred),
        (770.0, ShortLine::Modes),
        (1139.0, ShortLine::Modes),
    ] {
        assert_eq!(line(width, false), Some(holds), "{width}");
    }
    assert_eq!(line(1140.0, false), None, "three columns");
    // The app menu takes its own width of the steps before the transport is in
    // the middle, and none goes back.
    let mut last = ShortLine::Least;
    for width in 228..1236_u16 {
        let holds = line(f32::from(width), true).expect("no columns yet");
        assert!(holds >= last, "{width}: {last:?} to {holds:?}");
        // The title at its left decides these, so the menu costs them nothing.
        assert_eq!(holds >= ShortLine::Centred, width >= 690, "{width}");
        assert_eq!(holds >= ShortLine::Modes, width >= 770, "{width}");
        last = holds;
    }
    assert_eq!(last, ShortLine::Modes);
    assert_eq!(line(1236.0, true), None);
}

/// A pane a little taller than the short card takes no part off its line: the
/// card is drawn larger only with all of it ([`SHORT_FULL_WIDTH`]).
#[test]
fn a_taller_pane_takes_nothing_off_the_short_card() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for app_menu in [false, true] {
        let full = (228..1140_u16)
            .find(|width| short_room(f32::from(*width), app_menu).short() == Some(ShortLine::Modes))
            .map(f32::from);
        assert_eq!(full, Some(SHORT_FULL_WIDTH), "{app_menu}");
        for width in (228..1140_u16).step_by(3) {
            let width = f32::from(width);
            let least = short_room(width, app_menu).short();
            for height in 72..132_u16 {
                let pane = Size::new(width, f32::from(height));
                let line = in_pane_with(pane, app_menu).0.short();
                assert_eq!(line, least, "{pane:?}, {app_menu}");
            }
        }
    }
}

/// The short card names the album once its line holds a usual one after the
/// artist, and from there on at every width.
#[test]
fn the_short_card_names_the_album_once_it_fits() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for app_menu in [false, true] {
        let names = |width: f32| {
            let room = short_room(width, app_menu);
            let body = card_body(room);
            let holds = Holds {
                stars: false,
                song: true,
                extras: Extras {
                    keys: false,
                    dots: true,
                    app_menu,
                },
                small_keys: false,
            };
            let seats = Seats::new(&body, room.group_top(&body), holds, 0.0);
            names_album(room, seats.song)
        };
        let first = (228..2600_u16).find(|width| names(f32::from(*width)));
        assert_eq!(first, Some(if app_menu { 478 } else { 446 }));
        assert!((first.unwrap()..2600).all(|width| names(f32::from(width))));
    }
}

/// Everything on the short card is inside it and touches nothing else, at
/// every width, the app menu there or not.
#[test]
fn nothing_on_the_short_card_overlaps() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for (dots, app_menu) in [(false, false), (true, false), (false, true), (true, true)] {
        for width in 228..2600_u16 {
            let width = f32::from(width);
            let room = short_room(width, app_menu);
            let body = card_body(room);
            let line = room.short();
            let extras = Extras {
                keys: line.is_none(),
                dots: dots || line.is_some(),
                app_menu,
            };
            let holds = Holds {
                stars: stars_fit(&body, extras, 0.0),
                song: true,
                extras,
                small_keys: false,
            };
            let seats = Seats::new(&body, room.group_top(&body), holds, 0.0);
            let cover = body.tile.map_or_else(Rectangle::default, |tile| {
                assert_eq!(tile.side, 60.0, "{width}");
                Rectangle::new(Point::new(width - 6.0 - tile.side, 6.0), square(tile.side))
            });
            let toggle = |right: bool| {
                let end = seats.modes.x + seats.modes.width - SMALL_BUTTON;
                Rectangle {
                    x: if right { end } else { seats.modes.x },
                    width: SMALL_BUTTON.min(seats.modes.width),
                    ..seats.modes
                }
            };
            let parts = [
                ("song", seats.song),
                ("stars", seats.stars),
                ("heart", seats.heart),
                ("app menu", seats.app_menu),
                ("dots", seats.dots),
                ("seek", seats.seek),
                ("shuffle", toggle(false)),
                ("repeat", toggle(true)),
                ("transport", seats.transport),
                ("volume", seats.volume),
                ("keys", seats.key_row),
                ("cover", cover),
            ];
            let card = Rectangle::with_size(Size::new(width, SHORT_CARD));
            for (n, (name, at)) in parts.iter().enumerate() {
                if at.width == 0.0 {
                    continue;
                }
                let inside = card.intersection(at).unwrap_or_default();
                assert!(
                    (inside.width - at.width).abs() < 0.01
                        && (inside.height - at.height).abs() < 0.01,
                    "{name} at {width}: {at:?}"
                );
                for (other, beside) in &parts[n + 1..] {
                    let shared = at.intersection(beside).filter(|_| beside.width > 0.0);
                    assert!(
                        shared.is_none_or(|shared| shared.width < 0.01 || shared.height < 0.01),
                        "{name} and {other} at {width}: {at:?} {beside:?}"
                    );
                }
            }
            assert_eq!(seats.quality, Rectangle::default(), "in the tooltip only");
        }
    }
}

/// A station, or nothing to play, takes the heart and the stars off a short
/// card and moves no control.
#[test]
fn no_song_moves_a_control_on_the_short_card() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for width in [
        228.0, 314.0, 384.0, 405.0, 502.0, 558.0, 590.0, 690.0, 890.0, 1140.0, 1844.0,
    ] {
        for app_menu in [false, true] {
            let room = short_room(width, app_menu);
            let body = card_body(room);
            let extras = Extras {
                keys: false,
                dots: true,
                app_menu,
            };
            let seats = |song| {
                let holds = Holds {
                    stars: stars_fit(&body, extras, 0.0),
                    song,
                    extras,
                    small_keys: false,
                };
                Seats::new(&body, room.group_top(&body), holds, 0.0)
            };
            let (song, none) = (seats(true), seats(false));
            assert_eq!(none.heart, Rectangle::default(), "{width}");
            assert_eq!(
                Seats {
                    heart: song.heart,
                    stars: song.stars,
                    song: song.song,
                    ..none
                },
                song,
                "{width}"
            );
        }
    }
}

/// From the wide card's step the short one stands in the same columns: the
/// transport and the seek bar on the same x, keys of the same size, so a
/// window dragged lower moves them up and never aside. The song keeps one room
/// however wide the card, and a station has the whole column.
#[test]
fn the_short_wide_card_keeps_the_wide_ones_columns() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for app_menu in [false, true] {
        for width in (wide_step(app_menu) as u16..2600).step_by(13) {
            let seats = |height| {
                let (room, _) = in_pane_with(Size::new(f32::from(width), height), app_menu);
                let body = card_body(room);
                let extras = Extras {
                    keys: true,
                    dots: false,
                    app_menu,
                };
                let holds = Holds {
                    stars: stars_fit(&body, extras, 0.0),
                    song: true,
                    extras,
                    small_keys: false,
                };
                let station = Holds {
                    song: false,
                    ..holds
                };
                let of = |holds| Seats::new(&body, room.group_top(&body), holds, 0.0);
                let side = body.columns.expect("columns").side;
                assert_eq!(of(station).song.width, side + BUTTON_INSET, "{width}");
                (of(holds), holds.stars)
            };
            let ((tall, _), (short, stars)) = (seats(132.0), seats(SHORT_CARD));
            assert_eq!(
                (tall.seek.x, tall.seek.width),
                (short.seek.x, short.seek.width),
                "{width}"
            );
            assert_eq!(tall.transport.center_x(), short.transport.center_x());
            assert_eq!(tall.key_row.size(), short.key_row.size(), "{width}");
            assert_eq!(short.song.center_y(), SHORT_CARD / 2.0);
            assert_eq!(short.heart.center_y(), short.transport.center_y());
            // The heart, and the stars from where they fit after it, stay
            // with the song: at one place however wide the card.
            assert_eq!(short.song.x + short.song.width, 324.0, "{width}");
            assert_eq!(short.heart.x, 328.0, "{width}");
            assert_eq!(stars, width >= 1444, "{width}");
            if stars {
                assert_eq!(short.stars.x, 360.0, "{width}");
            }
        }
    }
}

/// A short card's line has no room for a mode key, whatever Card Mode Keys
/// says: its three dots are always there and list every mode, shuffle and
/// repeat too until they have buttons. In columns the setting is back in force.
#[test]
fn the_short_cards_dots_list_every_mode() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for keys in [
        CoverCardKeys::All,
        CoverCardKeys::OnlyActive,
        CoverCardKeys::None,
    ] {
        for width in [228.0, 558.0, 690.0, 770.0, 1100.0] {
            let room = short_room(width, false);
            assert_eq!(room.mode_keys(keys), CoverCardKeys::None, "{width}");
            assert_eq!(room.narrow(), width < 770.0, "{width}");
            for station in [false, true] {
                assert!(has_modes_menu(room, keys, station), "{width} {keys:?}");
            }
        }
        let wide = short_room(1274.0, false);
        assert_eq!(wide.mode_keys(keys), keys);
        assert_eq!(
            has_modes_menu(wide, keys, false),
            keys != CoverCardKeys::All
        );
    }
}

/// Over a cover the card never stacks, however tall that is.
#[test]
fn the_card_over_a_cover_never_stacks() {
    for width in (260..1200).step_by(9) {
        for height in [160.0, 400.0, 712.0, 1400.0] {
            let cover = Size::new(width as f32, height);
            let body = card_body(CardRoom::Cover(cover));
            assert!(body.tile.is_none_or(|tile| !tile.above), "{cover:?}");
        }
    }
}

/// A cover has room for the card exactly where the card its size picks
/// leaves the least gutters: the small cover never costs it a cover.
#[test]
fn the_card_fits_wherever_its_compact_rows_do() {
    for width in [260.0, 380.0, 420.0, 471.0, 572.0, 712.0, 1587.0] {
        for height in 100..400 {
            let cover = Size::new(width, height as f32);
            assert_eq!(
                card_fits(cover),
                cover.height >= card_size(cover).height + 2.0 * CARD_MIN_GUTTER,
                "{cover:?}"
            );
        }
    }
    // A strip of a cover: the compact rows, the small cover as tall.
    let strip = card_body(CardRoom::Cover(Size::new(1587.0, 160.0)));
    assert_eq!(strip.tile, Some(Tile::beside(108.0)));
    assert_eq!(strip.m, Metrics::COMPACT);
}

/// The slide moves the resting card by its height and gutter, down from
/// the bottom edge or up past the top one; the middle card drops out of
/// its slot, its shadow with it.
#[test]
fn the_slide_takes_the_card_out_past_its_edge() {
    let cover = Rectangle::new(Point::new(0.0, 0.0), square(712.0));
    let rest = card_rect(cover, CoverCardPosition::Bottom);
    let gone = card_slid_rect(
        cover,
        CoverCardPosition::Bottom,
        card_gutter(cover.size()),
        1.0,
    );
    assert!((gone.y - card_halo() - (cover.y + cover.height)).abs() < 0.01);
    assert_eq!(gone.size(), rest.size());
    // At any size: the f32 sums of a card stopped on the edge can end a hair
    // inside it, and its shadow stayed drawn along the bottom for as long as
    // it was hidden (Theater Mode in a window 1059 px high).
    for height in 300..2200 {
        let height = height as f32;
        let cover = Rectangle::new(Point::ORIGIN, Size::new(height * 16.0 / 9.0, height));
        let gutter = card_gutter(cover.size());
        let gone = card_slid_rect(cover, CoverCardPosition::Bottom, gutter, 1.0);
        assert!(gone.intersection(&cover).is_none(), "{gone:?} on {cover:?}");
    }
    // Top goes until its shadow, which falls down into the cover, has
    // left it too: stopped on the edge, it left the shadow drawn along
    // the cover's top (iced draws a container whose bounds overlap its
    // clip by any amount, and f32 sums leave a few 1e-5 px on some
    // sizes, such as this 559 px square).
    let gone = card_slid_rect(
        cover,
        CoverCardPosition::Top,
        card_gutter(cover.size()),
        1.0,
    );
    assert!((gone.y + gone.height + card_halo() - cover.y).abs() < 0.01);
    let odd = Rectangle::new(Point::new(0.0, 240.0), square(559.0));
    let gone = card_slid_rect(odd, CoverCardPosition::Top, card_gutter(odd.size()), 1.0);
    assert!(gone.intersection(&odd).is_none(), "{gone:?} on {odd:?}");

    let slot = card_clip(cover, CoverCardPosition::Middle);
    let gone = card_slid_rect(
        cover,
        CoverCardPosition::Middle,
        card_gutter(cover.size()),
        1.0,
    );
    assert!(
        (gone.y - card_halo() - (slot.y + slot.height)).abs() < 0.01,
        "the card's shadow has left its slot: {gone:?} {slot:?}"
    );
    let half = card_slid_rect(
        cover,
        CoverCardPosition::Middle,
        card_gutter(cover.size()),
        0.5,
    );
    let rest = card_rect(cover, CoverCardPosition::Middle);
    assert!(half.y > rest.y && half.y < slot.y + slot.height);
}

/// Top and Bottom sit their gutter in from their edge; Middle centred on
/// the cover's height. All three keep the width and the centring.
#[test]
fn the_three_positions_place_the_card_on_the_cover() {
    let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(900.0, 900.0));
    let card = card_rect(cover, CoverCardPosition::Bottom);
    assert_eq!(card.width, CARD_MAX_WIDTH);
    assert!((card.center_x() - cover.center_x()).abs() < 0.01);
    assert!((cover.y + cover.height - (card.y + card.height) - 40.0).abs() < 0.01);
    let top = card_rect(cover, CoverCardPosition::Top);
    assert!((top.y - (cover.y + 40.0)).abs() < 0.01);
    let middle = card_rect(cover, CoverCardPosition::Middle);
    assert!((middle.center_y() - cover.center_y()).abs() < 0.01);
    for card in [top, middle] {
        assert_eq!(card.size(), top.size());
        assert_eq!(card.x, top.x);
    }
}

/// The card is clipped to the cover on its edges and to its own slot in
/// the middle: its rest rect grown by its shadow's reach, cut to the
/// cover, so it rises from under its own place and sweeps nothing.
#[test]
fn the_middle_card_is_clipped_to_its_slot_and_the_edges_to_the_cover() {
    let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(700.0, 700.0));
    for position in [CoverCardPosition::Top, CoverCardPosition::Bottom] {
        assert_eq!(card_clip(cover, position), cover);
    }
    let rest = card_rect(cover, CoverCardPosition::Middle);
    let slot = card_clip(cover, CoverCardPosition::Middle);
    let halo = card_halo();
    assert!(halo > 0.0);
    assert!((slot.y - (rest.y - halo)).abs() < 0.01);
    assert!((slot.height - (rest.height + 2.0 * halo)).abs() < 0.01);
    assert!((slot.x - (rest.x - halo)).abs() < 0.01);
    // A short cover cuts the slot to itself.
    let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
    let slot = card_clip(strip, CoverCardPosition::Middle);
    assert!(slot.y >= strip.y && slot.y + slot.height <= strip.y + strip.height + 0.01);
    let rest = card_rect(strip, CoverCardPosition::Middle);
    assert!((rest.center_y() - strip.center_y()).abs() < 0.01);
    assert!(rest.y >= strip.y && rest.y + rest.height <= strip.y + strip.height);
}

#[test]
fn a_narrow_cover_keeps_a_margin_each_side() {
    let cover = Rectangle::new(Point::ORIGIN, Size::new(420.0, 420.0));
    let card = card_rect(cover, CoverCardPosition::Bottom);
    assert!((card.width - (420.0 - 2.0 * card_margin(420.0))).abs() < 0.01);
}

/// The stars, once a cover is wide enough for them, stay on every wider
/// cover: they give way only to width, so they never blink off at the small
/// cover's step and back on past it. With the app menu on the song row
/// ~535 px: the small cover never gives way to them. The mode keys go beside
/// that cover only where the stars still fit, so they blink none off either.
#[test]
fn the_stars_never_blink_as_a_cover_widens() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for extras in [DOTS_ALONE, ALL_KEYS, KEYS_AND_DOTS] {
        let fit = |width: u16| {
            let body = card_body(CardRoom::Cover(square(f32::from(width))));
            stars_fit(&body, extras, widest_keys(&body, extras))
        };
        for mode in [RoundedMode::On, RoundedMode::Off] {
            let _mode = RoundedModeGuard::set(mode);
            let first = (260..=900)
                .find(|&w| fit(w))
                .expect("the stars fit some cover");
            for w in first..=900 {
                assert!(
                    fit(w),
                    "{mode:?}, {extras:?}: stars at {first} px but not at {w}"
                );
            }
            assert!(!fit(260), "{mode:?}: the narrowest cover has no room");
        }
    }
}

/// The mode keys on the owner's card pane: two columns of four 24 px keys as
/// tall as the small cover, for 50 px of the rows; one for 22.
#[test]
fn the_mode_keys_stand_two_columns_wide_beside_the_small_cover() {
    let body = card_body(super::in_pane(Size::new(574.0, 132.0)).0);
    assert_eq!(key_spot(&body, ALL_KEYS), KeySpot::Beside);
    let key = key_size(body.m);
    assert_eq!(key, Size::new(24.0, 24.0));
    assert_eq!(
        body.tile,
        Some(Tile::beside(4.0 * key.height + 3.0 * KEY_GAP))
    );
    assert_eq!((keys_width(1), keys_width(2)), (22.0, 50.0));
    // One column is held with no key in it, the second opens at the fifth.
    assert_eq!([0, 1, 4, 5, 8].map(key_columns), [1, 1, 1, 2, 2]);
    // No key can stand: no room is held.
    assert_eq!(key_spot(&body, DOTS_ALONE), KeySpot::Nowhere);
}

/// Previous, play and next stand where they do with no mode key, at every
/// size, whatever the keys take off the rows' right end: the volume fits
/// there without touching next, and is a slider wherever it is one without
/// them (it was its icon alone in a tall pane), long enough to drag.
#[test]
fn the_mode_keys_move_no_transport_button_and_keep_the_volume_slider() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for mode in [RoundedMode::On, RoundedMode::Off] {
        let _mode = RoundedModeGuard::set(mode);
        for room in rooms() {
            let body = card_body(room);
            let transport = 2.0 * body.m.skip + body.m.play + 2.0 * TRANSPORT_GAP;
            let today = (body.rows() - transport) / 2.0;
            let holds = |extras| Holds {
                stars: false,
                song: true,
                extras,
                small_keys: false,
            };
            let without = Seats::new(&body, 0.0, holds(DOTS_ALONE), 0.0).transport;
            for extras in [ALL_KEYS, KEYS_AND_DOTS] {
                if key_spot(&body, extras) != KeySpot::Beside {
                    continue;
                }
                for columns in [1, 2] {
                    let keys = keys_width(columns);
                    let seats = Seats::new(&body, 0.0, holds(extras), keys);
                    assert_eq!(seats.transport, without, "{room:?}");
                    let fits = Volume::new(&body, keys);
                    assert_eq!(fits.slider.is_some(), body.slider.is_some(), "{room:?}");
                    let volume = fits.icon
                        + fits
                            .slider
                            .map_or(0.0, |length| VOLUME_GAP + length + BUTTON_INSET);
                    assert!(
                        volume <= today - keys + 0.01,
                        "{room:?}: {volume} of {} with {columns}",
                        today - keys
                    );
                    // The icon keeps 4 px of air each side of its glyph.
                    assert!(fits.icon >= SMALL_ICON + 8.0 - 0.01, "{room:?}: {fits:?}");
                    assert!(fits.slider.is_none_or(|length| length >= VOLUME_MIN));
                    // The speaker reads as one more transport button without
                    // the clear space repeat has: the slider gives that first.
                    if fits.slider.is_some_and(|length| length > VOLUME_MIN) {
                        let clear = today - keys - volume;
                        assert!(clear >= SIDE_CLEAR - 0.01, "{room:?}: {clear}");
                    }
                }
            }
        }
    }
}

/// Small keys on the artist's line leave the name at least 64 px and never
/// grow the row, down to the least pane, with every mode there and the app
/// menu on the card.
#[test]
fn the_small_keys_leave_the_artists_name_readable() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut narrowest = f32::MAX;
    for room in rooms() {
        let body = card_body(room);
        for (app_menu, dots, stars, heart) in [
            (false, false, true, true),
            (true, true, true, true),
            (false, true, false, true),
            (true, false, false, false),
        ] {
            let extras = Extras {
                keys: true,
                dots,
                app_menu,
            };
            if key_spot(&body, extras) != KeySpot::UnderStars {
                continue;
            }
            let stars = stars && stars_fit(&body, extras, 0.0);
            let corner = corner_width(stars, heart, extras);
            let width = small_key_width(&body, 8);
            let name = body.rows() - BUTTON_INSET - corner - artist_inset(8, width, corner);
            assert!(name >= ARTIST_FLOOR, "{room:?}: {name} px of name");
            assert!((SMALL_KEY_MIN..=SMALL_KEY.width).contains(&width));
            narrowest = narrowest.min(width);
        }
        let (title, artist) = song_lines_split(body.m);
        assert_eq!(title + artist, body.m.song_row);
        assert!(artist >= SMALL_KEY.height);
    }
    assert_eq!(narrowest, 14.0, "on the least pane");
}

/// Where the small cover stands beside rows too narrow for the keys, a card
/// on a 498 to ~530 px cover, and where it stands above them or nowhere, the
/// keys go under the stars.
#[test]
fn the_mode_keys_go_under_the_stars_where_they_have_no_room_beside_the_cover() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    let on = |cover: f32| {
        let body = card_body(CardRoom::Cover(square(cover)));
        (body.tile.is_some(), key_spot(&body, ALL_KEYS))
    };
    assert_eq!(on(400.0), (false, KeySpot::UnderStars));
    assert_eq!(on(498.0), (true, KeySpot::UnderStars));
    assert_eq!(on(540.0), (true, KeySpot::Beside));
    let stacked = card_body(super::in_pane(Size::new(420.0, 620.0)).0);
    assert!(stacks_small_cover(
        super::in_pane(Size::new(420.0, 620.0)).0
    ));
    assert_eq!(key_spot(&stacked, ALL_KEYS), KeySpot::UnderStars);
    // Every pane wide enough for the whole card has them beside the cover,
    // the app menu and the three dots on it too.
    let whole = card_body(super::in_pane(Size::new(PANE_FULL_WIDTH, 172.0)).0);
    let most = Extras {
        app_menu: true,
        ..KEYS_AND_DOTS
    };
    assert_eq!(key_spot(&whole, most), KeySpot::Beside);
}

/// A lit key's icon reads on its fill at 4.5:1 or better in every shipped
/// theme, light and dark, where a theme's own ink on its accent does not.
#[test]
fn a_lit_key_reads_on_every_theme() {
    let mut own_is_faint = 0;
    for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
        // What `accent_fill()` and `on_accent_fill()` give on that theme.
        let (fill, own) = (theme.accent_bright, theme.bg0_hard);
        let icon = keys::icon_on(fill, own);
        let contrast = theme::contrast_ratio(fill, icon);
        assert!(contrast >= 4.5, "{name}/{mode}: {contrast:.2}");
        own_is_faint += usize::from(icon != own);
    }
    assert!(own_is_faint > 0, "no theme needs the stronger ink");
}

/// The owner's card pane (582 x 138) and their narrow window's (788 x 138)
/// have the stars; the least pane does not.
#[test]
fn the_stars_fit_the_owners_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::Off);
    let fits = |pane: Size| {
        let (room, _) = in_pane(pane);
        stars_fit(&card_body(room), DOTS_ALONE, 0.0)
    };
    assert!(fits(Size::new(582.0, 138.0)));
    assert!(fits(Size::new(788.0, 138.0)));
    assert!(!stars_fit(
        &card_body(super::in_pane(PANE_MIN_CARD).0),
        DOTS_ALONE,
        0.0
    ));
}

/// The card on screen: laid out by the software renderer as the window
/// lays it out (no GPU needed), and pressed or wheeled.
mod on_screen {
    use iced::{
        Event, Point, Rectangle, Size,
        advanced::{
            Layout, Shell, Widget as _, layout,
            renderer::{Headless, Settings},
            shell::{Bus, Waker},
            widget::Tree,
        },
        mouse, touch, window,
    };

    use super::{super::*, ALL_KEYS, NO_KEYS, TINTED, short_room};
    use crate::widgets::{
        player_bar::{card_mode_keys, mode_descriptor_tests::sample_data},
        pointer_gate::PointerGate,
    };

    async fn software_renderer() -> iced::Renderer {
        <iced::Renderer as Headless>::new(Settings::default(), Some("tiny-skia"))
            .await
            .expect("the software renderer needs no GPU")
    }

    /// Private mode shows on the card's app menu, as on the bars'.
    #[tokio::test]
    async fn private_mode_changes_the_app_menus_icon() {
        let mut renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let mut bar = sample_data();
        let mut drawn = |private| {
            bar.private_mode = private;
            let button = super::super::rows::app_menu_button(&bar, SMALL_BUTTON);
            crate::test_helpers::picture(&mut renderer, button, Size::new(28, 28))
        };
        assert!(drawn(true) != drawn(false));
    }

    /// A song playing 20 s into 3:20, with a queue behind it.
    fn playing_bar() -> PlayerBarViewData {
        let mut bar = sample_data();
        bar.track_title = "A Song".to_owned();
        bar.track_artist = "An Artist".to_owned();
        bar.has_queue = true;
        bar.playback_duration = 200;
        bar.playback_position = 20;
        bar.playhead.secs = 20.0;
        bar
    }

    /// The playing song, rated three stars, its heart `starred`.
    fn card_song(starred: bool) -> CardSong {
        CardSong {
            id: "song-1".to_owned(),
            starred,
            rating: Some(3),
        }
    }

    /// No picture of the playing cover yet: the glyph in its place.
    const NO_PICTURE: CardCover = CardCover {
        under: None,
        over: None,
        shown: 1.0,
        station: false,
    };

    /// What `events` at `at` (card coordinates) send to the card drawn
    /// for `cover` from `bar`, behind the layer's gate `live` or not.
    fn card_events(
        renderer: &iced::Renderer,
        bar: &PlayerBarViewData,
        starred: Option<bool>,
        cover: Size,
        live: bool,
        events: &[Event],
        at: Point,
    ) -> Vec<PlayerBarMessage> {
        let drawn = (TINTED, CardGround::Theme, NO_PICTURE);
        card_on(renderer, bar, starred, true, drawn, cover, live, events, at)
    }

    /// [`card_events`] on a surface, its ground and the cover it draws.
    #[expect(
        clippy::too_many_arguments,
        reason = "what is drawn and what is done to it, for one test each"
    )]
    fn card_on(
        renderer: &iced::Renderer,
        bar: &PlayerBarViewData,
        starred: Option<bool>,
        rating_stars: bool,
        drawn: (CoverCardSurface, CardGround, CardCover),
        cover: Size,
        live: bool,
        events: &[Event],
        at: Point,
    ) -> Vec<PlayerBarMessage> {
        card_run(
            renderer,
            bar,
            starred,
            rating_stars,
            drawn,
            cover,
            live,
            events,
            at,
        )
        .0
    }

    /// [`card_on`], and whether the card captured each event (a captured
    /// event reaches nothing around the card: its menu, the cover).
    #[expect(
        clippy::too_many_arguments,
        reason = "what is drawn and what is done to it, for one test each"
    )]
    fn card_run(
        renderer: &iced::Renderer,
        bar: &PlayerBarViewData,
        starred: Option<bool>,
        rating_stars: bool,
        (surface, ground, picture): (CoverCardSurface, CardGround, CardCover),
        cover: Size,
        live: bool,
        events: &[Event],
        at: Point,
    ) -> (Vec<PlayerBarMessage>, Vec<bool>) {
        let data = CoverCardData {
            bar,
            song: starred.map(card_song),
            rating_stars,
            mode_keys: NO_KEYS,
            keys: CardKeys::default(),
            format_info: FormatPlace::Card,
            song_menu: (false, None),
            menu_open: false,
            song_offers: Default::default(),
            ground,
            cover: picture,
            room: CardRoom::Cover(cover),
            surface,
            corners: CoverCardCorners::MatchApp,
            visualizer: None,
            at_top: false,
        };
        run(renderer, data, live, events, at)
    }

    /// [`card_run`] on the card `data` draws.
    fn run(
        renderer: &iced::Renderer,
        data: CoverCardData<'_>,
        live: bool,
        events: &[Event],
        at: Point,
    ) -> (Vec<PlayerBarMessage>, Vec<bool>) {
        let size = match data.room {
            CardRoom::Cover(_) | CardRoom::PlainCover(_) => card_size_in(data.room),
            CardRoom::Pane { size, .. } => size,
        };
        let mut card = PointerGate::new(cover_card(data), live);
        let mut tree = Tree::new(&card);
        tree.diff(&mut card);
        card.layout(&mut tree, renderer, &layout::Limits::new(Size::ZERO, size));
        static HEADLESS: window::Headless = window::Headless;
        let mut bus = Bus::new();
        let laid_out = Layout::new(tree.size);
        let mut captured = Vec::new();
        for event in events {
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            card.update(
                &mut tree,
                event,
                laid_out,
                mouse::Cursor::Available(at),
                renderer,
                &mut shell,
                &Rectangle::with_size(size),
            );
            captured.push(shell.is_event_captured());
        }
        // Any event tells the card the pointer is on it ([`hovers`]).
        let sent = bus
            .drain()
            .map(|(message, _)| message)
            .filter(|message| !matches!(message, PlayerBarMessage::CardHovered(_)))
            .collect();
        (sent, captured)
    }

    /// What the card says of a pointer that moves through `path`.
    fn hovers(renderer: &iced::Renderer, data: CoverCardData<'_>, path: &[Point]) -> Vec<bool> {
        let size = match data.room {
            CardRoom::Cover(_) | CardRoom::PlainCover(_) => card_size_in(data.room),
            CardRoom::Pane { size, .. } => size,
        };
        let mut card = cover_card(data);
        let mut tree = Tree::new(&card);
        tree.diff(&mut card);
        card.layout(&mut tree, renderer, &layout::Limits::new(Size::ZERO, size));
        static HEADLESS: window::Headless = window::Headless;
        let mut bus = Bus::new();
        let laid_out = Layout::new(tree.size);
        for &position in path {
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            card.update(
                &mut tree,
                &Event::Mouse(mouse::Event::CursorMoved { position }),
                laid_out,
                mouse::Cursor::Available(position),
                renderer,
                &mut shell,
                &Rectangle::with_size(size),
            );
        }
        bus.drain()
            .filter_map(|(message, _)| match message {
                PlayerBarMessage::CardHovered(over) => Some(over),
                _ => None,
            })
            .collect()
    }

    /// What one wheel notch at `at` sends to the playing song's card.
    fn wheel_at(
        renderer: &iced::Renderer,
        cover: Size,
        live: bool,
        at: Point,
    ) -> Vec<PlayerBarMessage> {
        card_events(
            renderer,
            &playing_bar(),
            Some(false),
            cover,
            live,
            &[Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
            })],
            at,
        )
    }

    /// The volume steps one wheel notch makes, read from what was sent.
    fn volume_steps(sent: &[PlayerBarMessage]) -> Vec<f32> {
        sent.iter()
            .filter_map(|message| match message {
                PlayerBarMessage::ScrollVolume(step) => Some(*step),
                _ => None,
            })
            .collect()
    }

    /// The wheel anywhere on the shown card sets the volume by the bar's
    /// own step, as anywhere on the docked bar: on the title, on the seek
    /// row's elapsed time, on the card's padding, and on the volume
    /// slider once (the slider takes it, the card adds no second step).
    #[tokio::test]
    async fn the_wheel_anywhere_on_the_card_sets_the_volume() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let size = card_size(cover);
        let body = card_body(CardRoom::Cover(cover));
        let Body { m, padding, .. } = body;
        let step =
            crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 });
        let seek_y = padding + m.song_row + m.row_gap + SEEK_ROW / 2.0;
        let spots = [
            ("the title", Point::new(padding + 30.0, padding + 10.0)),
            ("the elapsed time", Point::new(padding + 3.0, seek_y)),
            ("the padding", Point::new(4.0, size.height / 2.0)),
            (
                "the volume slider",
                Point::new(
                    size.width - padding - body.beside() - VOLUME_LENGTH / 2.0,
                    size.height - padding - m.transport_row / 2.0,
                ),
            ),
        ];
        for (name, at) in spots {
            assert_eq!(
                volume_steps(&wheel_at(&renderer, cover, true, at)),
                vec![step],
                "the wheel on {name} at {at:?} on a {size:?} card"
            );
        }
        // The compact card's volume is its icon alone; the wheel there
        // still sets it.
        let compact = Size::new(400.0, 400.0);
        let small = card_size(compact);
        let Body { m, padding, .. } = card_body(CardRoom::Cover(compact));
        let icon = Point::new(
            small.width - padding - SMALL_BUTTON / 2.0,
            small.height - padding - m.transport_row / 2.0,
        );
        assert_eq!(
            volume_steps(&wheel_at(&renderer, compact, true, icon)),
            vec![step]
        );
    }

    /// The small cover is part of the card on every surface: the wheel on it
    /// sets the volume, and so it does with no picture landed yet.
    #[tokio::test]
    async fn the_wheel_on_the_small_cover_sets_the_volume() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let size = card_size(cover);
        let step =
            crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 });
        let picture = CardCover {
            over: Some(CardPictures {
                ground: image::Handle::from_rgba(1, 1, vec![90, 20, 20, 255]),
                tile: image::Handle::from_rgba(1, 1, vec![200, 40, 40, 255]),
            }),
            ..NO_PICTURE
        };
        let tint = CardGround::Tinted {
            color: Color::BLACK,
            shown: 1.0,
        };
        for (surface, ground) in [
            (TINTED, tint),
            (CoverCardSurface::Frosted, CardGround::Frosted),
            (CoverCardSurface::Theme, CardGround::Theme),
        ] {
            for drawn in [NO_PICTURE, picture.clone()] {
                let sent = card_on(
                    &renderer,
                    &playing_bar(),
                    Some(false),
                    true,
                    (surface, ground, drawn),
                    cover,
                    true,
                    &[Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                    })],
                    Point::new(size.width - PADDING - 70.0, size.height / 2.0),
                );
                assert_eq!(volume_steps(&sent), vec![step], "{surface}");
            }
        }
    }

    /// The wide card is the same tree of widgets as the tall one, so crossing
    /// the step keeps every one of them: a title's scroll, a held slider, the
    /// star under the pointer.
    #[tokio::test]
    async fn the_wide_card_is_the_same_tree() {
        fn shape(tree: &Tree) -> (iced::advanced::widget::tree::Tag, Vec<String>) {
            let below = tree
                .children
                .iter()
                .map(|tree| format!("{:?}", shape(tree)));
            (tree.tag, below.collect())
        }
        // The strip's Click Action adds a part; the mode keys and the seek bar read the theme.
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let bar = playing_bar();
        let grown = |room: CardRoom| {
            let mut card = cover_card(keyed(&bar, room, NO_KEYS));
            let mut tree = Tree::new(&card);
            tree.diff(&mut card);
            shape(&tree)
        };
        let tall = grown(super::super::in_pane(Size::new(1000.0, 132.0)).0);
        assert_eq!(tall, grown(WIDE));
        assert_eq!(tall, grown(CardRoom::Cover(Size::new(712.0, 712.0))));
        assert_eq!(
            tall,
            grown(super::super::in_pane(Size::new(420.0, 620.0)).0),
            "a stacked one"
        );
        assert_eq!(tall, grown(short_room(1844.0, false)), "a short one");
        // A card without a small cover, and the volume's icon alone: the same
        // controls, whose layer is over the ground's and the visualizer's.
        let compact = super::super::in_pane(Size::new(380.0, 132.0)).0;
        assert!(compact.compact() && !compact.narrow());
        let controls = |room| {
            let mut card = cover_card(keyed(&bar, room, NO_KEYS));
            let mut tree = Tree::new(&card);
            tree.diff(&mut card);
            shape(&tree.children[0].children[GROUND_LAYERS + 1])
        };
        assert!(controls(compact) == controls(WIDE), "a compact one");
    }

    /// A drag of the volume outlives a pane that stacks the card under it,
    /// another surface picked and the mode keys coming to stand beside it:
    /// the rows keep their place in the tree, so the release still commits
    /// the volume.
    #[tokio::test]
    async fn a_volume_drag_outlives_a_step_of_the_card() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        let card = |pane: Size, surface, mode_keys| {
            let (room, _) = in_pane(pane);
            let card = cover_card(CoverCardData {
                bar: &bar,
                song: Some(card_song(false)),
                rating_stars: true,
                mode_keys,
                keys: card_mode_keys(&bar, mode_keys, None),
                format_info: FormatPlace::Card,
                song_menu: (false, None),
                menu_open: false,
                song_offers: Default::default(),
                ground: CardGround::Theme,
                cover: NO_PICTURE,
                room,
                surface,
                corners: CoverCardCorners::MatchApp,
                visualizer: None,
                at_top: false,
            });
            (card, room)
        };
        let frosted = CoverCardSurface::Frosted;
        let wide = Size::new(600.0, 172.0 + 2.0 * PANE_MARGIN);
        let all = CoverCardKeys::All;
        let columns = Size::new(1280.0, 132.0 + 2.0 * PANE_MARGIN);
        // The same two in a window dragged under the limit, and back.
        let short = Size::new(600.0, SHORT_CARD + 2.0 * PANE_MARGIN);
        let short_columns = Size::new(1280.0, SHORT_CARD + 2.0 * PANE_MARGIN);
        for (from, pane, surface, keys) in [
            (wide, Size::new(420.0, 420.0), frosted, NO_KEYS),
            (wide, wide, TINTED, NO_KEYS),
            (wide, wide, frosted, all),
            (wide, Size::new(420.0, 420.0), frosted, all),
            (wide, columns, frosted, NO_KEYS),
            (wide, columns, frosted, all),
            (columns, wide, frosted, NO_KEYS),
            (wide, short, frosted, NO_KEYS),
            (short, wide, frosted, NO_KEYS),
            (short, Size::new(320.0, short.height), frosted, NO_KEYS),
            // To the volume's icon alone.
            (wide, Size::new(300.0, columns.height), frosted, NO_KEYS),
            (wide, PANE_MIN_CARD, frosted, NO_KEYS),
            (wide, Size::new(300.0, 500.0), frosted, all),
            (columns, short_columns, frosted, all),
            (short_columns, columns, frosted, all),
        ] {
            let (mut before, room) = card(from, frosted, NO_KEYS);
            let mut tree = Tree::new(&before);
            tree.diff(&mut before);
            let size = room.size();
            let limits = layout::Limits::new(Size::ZERO, size);
            before.layout(&mut tree, &renderer, &limits);
            let Body { m, padding, .. } = card_body(room);
            let on_slider = if from == short || from == short_columns {
                let holds = Holds {
                    stars: false,
                    song: true,
                    extras: ALL_KEYS,
                    small_keys: false,
                };
                let body = card_body(room);
                let seat = Seats::new(&body, room.group_top(&body), holds, 0.0).volume;
                Point::new(seat.x + seat.width - 20.0, seat.center_y())
            } else if room.wide() {
                Point::new(size.width - 136.0 - 55.0, 94.0)
            } else {
                Point::new(
                    size.width - padding - m.rows_height() - TILE_GAP - VOLUME_LENGTH / 2.0,
                    size.height - padding - m.transport_row / 2.0,
                )
            };
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let [press, release] = click();
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            before.update(
                &mut tree,
                &press,
                Layout::new(size),
                mouse::Cursor::Available(on_slider),
                &renderer,
                &mut shell,
                &Rectangle::with_size(size),
            );
            let (mut after, room) = card(pane, surface, keys);
            tree.diff(&mut after);
            let size = room.size();
            let limits = layout::Limits::new(Size::ZERO, size);
            after.layout(&mut tree, &renderer, &limits);
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            after.update(
                &mut tree,
                &release,
                Layout::new(size),
                mouse::Cursor::Available(on_slider),
                &renderer,
                &mut shell,
                &Rectangle::with_size(size),
            );
            let sent: Vec<_> = bus
                .drain()
                .map(|(message, _)| message)
                .filter(|message| !matches!(message, PlayerBarMessage::CardHovered(_)))
                .collect();
            assert!(
                matches!(sent.last(), Some(PlayerBarMessage::VolumeCommitted(_))),
                "to {pane:?} on {surface}: {sent:?}"
            );
        }
    }

    /// The heart's centre on the full card over `cover`: left of the ⋯,
    /// at the song row's middle.
    fn heart_spot(cover: Size) -> Point {
        let size = card_size(cover);
        let body = card_body(CardRoom::Cover(cover));
        let Body { m, padding, .. } = body;
        let right = size.width - Body::rows_inset(padding) - body.beside();
        Point::new(
            right - KEBAB_WIDTH - 4.0 - SMALL_BUTTON / 2.0,
            padding + m.song_row / 2.0,
        )
    }

    fn click() -> [Event; 2] {
        [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]
    }

    fn stars(sent: &[PlayerBarMessage]) -> usize {
        sent.iter()
            .filter(|message| {
                matches!(
                    message,
                    PlayerBarMessage::StripContextAction(StripContextEntry::ToggleStar)
                )
            })
            .count()
    }

    /// The heart stars the playing song; with no song playing (nothing
    /// queued) the card draws none, and a click there stars nothing (it
    /// toasted "No track is currently playing").
    #[tokio::test]
    async fn the_heart_is_there_only_for_a_song() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let at = heart_spot(cover);
        let sent = card_events(
            &renderer,
            &playing_bar(),
            Some(false),
            cover,
            true,
            &click(),
            at,
        );
        assert_eq!(stars(&sent), 1, "{sent:?}");
        let sent = card_events(&renderer, &sample_data(), None, cover, true, &click(), at);
        assert_eq!(stars(&sent), 0, "{sent:?}");
    }

    /// Star `n`'s centre on the full card over `cover`: left of the heart,
    /// on its line.
    fn star_spot(cover: Size, n: u8) -> Point {
        let heart = heart_spot(cover);
        let span = crate::widgets::rating_stars::span(SMALL_ICON, STARS_GAP);
        let span_right = heart.x - SMALL_BUTTON / 2.0 - SONG_ROW_GAP - STARS_CLEAR;
        let pitch = SMALL_ICON + STARS_GAP;
        Point::new(
            span_right - span + f32::from(n - 1) * pitch + SMALL_ICON / 2.0,
            heart.y,
        )
    }

    fn rated(sent: &[PlayerBarMessage]) -> Vec<(String, u8)> {
        sent.iter()
            .filter_map(|message| match message {
                PlayerBarMessage::RateSong(id, star) => Some((id.clone(), *star)),
                _ => None,
            })
            .collect()
    }

    /// A press on a star rates the song the card drew, that star; the
    /// card's other presses still reach their buttons.
    #[tokio::test]
    async fn a_star_rates_the_song_the_card_drew() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        for n in 1..=5 {
            let sent = card_events(
                &renderer,
                &playing_bar(),
                Some(false),
                cover,
                true,
                &click(),
                star_spot(cover, n),
            );
            assert_eq!(rated(&sent), vec![("song-1".to_owned(), n)], "star {n}");
            assert_eq!(stars(&sent), 0, "no love from star {n}");
        }
    }

    /// The 8 px past star 5 take no press: a slip off it never loves the
    /// song (a love rates it five). The heart beyond still does.
    #[tokio::test]
    async fn the_stars_leave_the_heart_clear() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let five = star_spot(cover, 5);
        let heart = heart_spot(cover);
        let gap_left = five.x + SMALL_ICON / 2.0;
        let gap_right = heart.x - SMALL_BUTTON / 2.0;
        assert!(gap_right - gap_left >= 8.0, "{gap_left}..{gap_right}");
        let slip = Point::new(gap_left + 3.0, five.y);
        let sent = card_events(
            &renderer,
            &playing_bar(),
            Some(false),
            cover,
            true,
            &click(),
            slip,
        );
        assert!(rated(&sent).is_empty() && stars(&sent) == 0, "{sent:?}");
    }

    /// The wheel on the stars sets the volume, as anywhere on the card; a
    /// right press on them rates nothing (it opens the card's menu, as one
    /// on the heart does).
    #[tokio::test]
    async fn the_wheel_and_the_right_button_pass_over_the_stars() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let at = star_spot(cover, 3);
        let step =
            crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 });
        assert_eq!(
            volume_steps(&wheel_at(&renderer, cover, true, at)),
            vec![step]
        );
        let press = |button| {
            card_run(
                &renderer,
                &playing_bar(),
                Some(false),
                true,
                (TINTED, CardGround::Theme, NO_PICTURE),
                cover,
                true,
                &[Event::Mouse(mouse::Event::ButtonPressed(button))],
                at,
            )
        };
        let (sent, captured) = press(mouse::Button::Right);
        assert!(rated(&sent).is_empty(), "{sent:?}");
        assert_eq!(
            captured,
            [false],
            "a right press reaches the menu around the card"
        );
        let (sent, captured) = press(mouse::Button::Left);
        assert_eq!(rated(&sent), vec![("song-1".to_owned(), 3)]);
        assert_eq!(captured, [true], "a left press on a star is the star's");
    }

    /// Rating Stars off: no stars, so a press where star 4 sits rates
    /// nothing.
    #[tokio::test]
    async fn the_setting_off_draws_no_stars() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let at = star_spot(cover, 4);
        let drawn = (TINTED, CardGround::Theme, NO_PICTURE);
        let sent = card_on(
            &renderer,
            &playing_bar(),
            Some(false),
            false,
            drawn.clone(),
            cover,
            true,
            &click(),
            at,
        );
        assert!(rated(&sent).is_empty(), "{sent:?}");
        let sent = card_on(
            &renderer,
            &playing_bar(),
            Some(false),
            true,
            drawn,
            cover,
            true,
            &click(),
            at,
        );
        assert_eq!(rated(&sent), vec![("song-1".to_owned(), 4)], "on, it rates");
    }

    /// No stars without a song (a station, nothing queued), and none on a
    /// hidden card, clicked or touched (its gate passes no cursor, but every
    /// event, a touch's position with it).
    #[tokio::test]
    async fn the_stars_rate_only_a_shown_songs_card() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let at = star_spot(cover, 4);
        let touch = [Event::Touch(touch::Event::FingerPressed {
            id: touch::Finger(0),
            position: at,
        })];
        let sent = card_events(&renderer, &sample_data(), None, cover, true, &click(), at);
        assert!(rated(&sent).is_empty(), "no song: {sent:?}");
        let on_card = |live, events: &[Event]| {
            rated(&card_events(
                &renderer,
                &playing_bar(),
                Some(false),
                cover,
                live,
                events,
                at,
            ))
        };
        assert!(on_card(false, &click()).is_empty(), "hidden, clicked");
        assert!(on_card(false, &touch).is_empty(), "hidden, touched");
        assert_eq!(
            on_card(true, &touch),
            vec![("song-1".to_owned(), 4)],
            "shown, a touch rates"
        );
    }

    /// The card with the mode keys `mode_keys` gives it, in `room`.
    fn keyed(
        bar: &PlayerBarViewData,
        room: CardRoom,
        mode_keys: CoverCardKeys,
    ) -> CoverCardData<'_> {
        CoverCardData {
            bar,
            song: (!bar.is_radio).then(|| card_song(false)),
            rating_stars: true,
            mode_keys,
            keys: card_mode_keys(bar, mode_keys, None),
            format_info: FormatPlace::Card,
            song_menu: (false, None),
            menu_open: false,
            song_offers: Default::default(),
            ground: CardGround::Theme,
            cover: NO_PICTURE,
            room,
            surface: TINTED,
            corners: CoverCardCorners::MatchApp,
            visualizer: None,
            at_top: false,
        }
    }

    /// The card of a 1280 px window's pane along its bottom.
    const WIDE: CardRoom = CardRoom::Pane {
        size: Size::new(1274.0, 132.0),
        form: PaneForm::Wide,
    };

    /// Seat `n` of eight keys: beside the small cover, or on the artist's
    /// line.
    fn seat(room: CardRoom, n: usize) -> Point {
        let body = card_body(room);
        let size = match room {
            CardRoom::Cover(_) | CardRoom::PlainCover(_) => card_size_in(room),
            CardRoom::Pane { size, .. } => size,
        };
        let top = room.group_top(&body);
        let extras = super::ALL_KEYS;
        if body.columns.is_some() {
            // One row of 28 px keys that ends 16 px before the cover.
            return Point::new(size.width - 136.0 - 14.0 - (7 - n) as f32 * 32.0, 52.0);
        }
        if key_spot(&body, extras) == KeySpot::Beside {
            let key = key_size(body.m);
            let (column, line) = (n / COLUMN_KEYS, n % COLUMN_KEYS);
            let cover = size.width - body.padding - body.beside() + TILE_GAP;
            return Point::new(
                cover - KEYS_TO_COVER - key.width / 2.0 - column as f32 * (key.width + KEY_GAP),
                top + key.height / 2.0 + line as f32 * (key.height + KEY_GAP),
            );
        }
        let (title, artist) = song_lines_split(body.m);
        let width = small_key_width(&body, 8);
        let right = size.width - body.padding - body.beside();
        Point::new(
            right - width / 2.0 - (7 - n) as f32 * (width + SMALL_KEY_GAP),
            top + body.above_the_rows() + title + artist / 2.0,
        )
    }

    /// The rooms of every shape the keys take: the owner's pane, a cover, a
    /// tall pane, a narrow cover, the least pane, a stacked one and a wide one.
    fn key_rooms() -> [CardRoom; 7] {
        [
            super::super::in_pane(Size::new(574.0, 132.0)).0,
            CardRoom::Cover(Size::new(712.0, 712.0)),
            super::super::in_pane(Size::new(600.0, 300.0)).0,
            CardRoom::Cover(Size::new(420.0, 420.0)),
            super::super::in_pane(PANE_MIN_CARD).0,
            super::super::in_pane(Size::new(420.0, 620.0)).0,
            WIDE,
        ]
    }

    /// A card in `room` whose song is a FLAC resampled to 96 kHz under
    /// Bit-Perfect.
    fn resampled_bar() -> PlayerBarViewData {
        let mut bar = playing_bar();
        bar.format_suffix = "flac".to_owned();
        bar.sample_rate = 44_100;
        bar.bitrate = 1411;
        bar.bit_perfect_mode = nokkvi_data::types::player_settings::BitPerfectMode::Strict;
        bar.bit_perfect_status = crate::state::BitPerfectStatus::Resampled {
            device_rate: 96_000,
        };
        bar.bit_perfect_holder = Some("Zen".to_owned());
        bar
    }

    /// The card says what the sound is only where it is asked to and has the
    /// room: never over a cover, and never while a strip on screen does.
    #[tokio::test]
    async fn the_quality_line_is_drawn_where_it_has_the_room() {
        let mut renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let bar = resampled_bar();
        let mut drawn = |room: CardRoom, format_info| {
            let data = CoverCardData {
                format_info,
                ..keyed(&bar, room, NO_KEYS)
            };
            let size = data.room.card(&card_body(room));
            let size = Size::new(size.width as u32, size.height as u32);
            crate::test_helpers::picture(&mut renderer, cover_card(data), size)
        };
        let pane = |width| super::super::in_pane_with(Size::new(width, 132.0), false).0;
        for (room, has_it) in [
            (WIDE, true),
            (pane(994.0), true),
            (pane(558.0), false),
            (CardRoom::Cover(Size::new(712.0, 712.0)), false),
        ] {
            let on_card = drawn(room, FormatPlace::Card);
            assert_eq!(
                on_card != drawn(room, FormatPlace::Strip),
                has_it,
                "{room:?}"
            );
        }
    }

    /// The elapsed time's tooltip has the whole line on every card that does
    /// not draw it whole, and what the output device does to it where no key
    /// says so; the remaining time's the song's length. A station has the
    /// first of its stream and no length, an empty card neither.
    #[test]
    fn the_times_say_what_the_card_has_no_room_for() {
        use quality::Shows;
        let bar = resampled_bar();
        let line = "FLAC 44.1kHz · 1411kbps";
        let tip = |shown: Option<Shows>, status| {
            let whole = quality::is_whole(&bar, shown, 400.0);
            quality::elapsed_tip(&bar, FormatPlace::Card, whole, status)
        };
        assert_eq!(tip(None, false).as_deref(), Some(line));
        assert_eq!(tip(Some(Shows::Codec), false).as_deref(), Some(line));
        assert_eq!(tip(Some(Shows::CodecAndRate), false), None);
        assert!(!tip(Some(Shows::All), true).expect("why").contains("FLAC"));
        let whole = tip(None, true).expect("a tooltip");
        assert!(
            whole.starts_with(line) && whole.contains("by Zen"),
            "{whole}"
        );
        assert_eq!(
            quality::remaining_tip(&bar).as_deref(),
            Some("Length: 3:20")
        );
        let empty = sample_data();
        assert_eq!(
            quality::elapsed_tip(&empty, FormatPlace::Card, false, true),
            None
        );
        // A strip on screen says all of it, its badge's own tooltip why. With
        // Format Info off nothing on screen does, so the tooltip still can.
        let beside_a_strip = quality::elapsed_tip(&bar, FormatPlace::Strip, false, true);
        assert_eq!(beside_a_strip, None);
        let off = quality::elapsed_tip(&bar, FormatPlace::Nowhere, false, false);
        assert_eq!(off.as_deref(), Some(line));
        assert_eq!(quality::remaining_tip(&empty), None);
        let mut station = resampled_bar();
        station.is_radio = true;
        station.radio_name = Some("A Station".to_owned());
        let tip = quality::elapsed_tip(&station, FormatPlace::Card, false, false);
        assert_eq!(tip.as_deref(), Some(line));
        assert_eq!(quality::remaining_tip(&station), None);
    }

    /// What shows is picked by the longest the line usually gets. A song whose
    /// own is longer is cut at the narrowest of those rooms, and then the
    /// tooltip has it whole.
    #[test]
    fn a_line_longer_than_the_usual_ones_is_whole_in_the_tooltip() {
        use quality::Shows;
        let mut bar = resampled_bar();
        for shows in [Shows::CodecAndRate, Shows::All] {
            bar.sample_rate = 44_100;
            bar.bitrate = 1411;
            let narrowest = (0..600)
                .map(|room| room as f32)
                .find(|room| Shows::in_room(*room) == Some(shows))
                .expect("a room that shows it");
            assert!(quality::is_whole(&bar, Some(shows), narrowest));
            bar.sample_rate = 352_800;
            bar.bitrate = 11_290;
            assert!(
                !quality::is_whole(&bar, Some(shows), narrowest),
                "{shows:?}"
            );
            assert!(quality::is_whole(&bar, Some(shows), narrowest + 80.0));
        }
    }

    /// Bit-Perfect's key wears a dot while the sound is resampled all the
    /// same, on every kind of card, and none while it holds.
    #[tokio::test]
    async fn a_dot_on_the_bit_perfect_key_says_it_does_not_hold() {
        let mut renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let mut drawn = |room: CardRoom, status| {
            let bar = PlayerBarViewData {
                bit_perfect_status: status,
                ..resampled_bar()
            };
            let data = CoverCardData {
                format_info: FormatPlace::Strip,
                ..keyed(&bar, room, CoverCardKeys::All)
            };
            let size = data.room.card(&card_body(room));
            let size = Size::new(size.width.ceil() as u32, size.height.ceil() as u32);
            crate::test_helpers::picture(&mut renderer, cover_card(data), size)
        };
        use crate::state::BitPerfectStatus::{Resampled, Unknown, Verified};
        for room in key_rooms() {
            let holds = drawn(room, Verified);
            assert!(holds == drawn(room, Unknown), "{room:?}");
            let resampled = drawn(
                room,
                Resampled {
                    device_rate: 96_000,
                },
            );
            assert!(holds != resampled, "{room:?}");
        }
    }

    /// A left click on the song's text runs the metadata strip's Click Action,
    /// a right one opens the song's menu there as before, and the empty stretch
    /// after the text is no button. With the action off neither is the text.
    #[tokio::test]
    async fn a_click_on_the_song_runs_the_strips_action() {
        use nokkvi_data::types::player_settings::StripClickAction;
        let renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let was = crate::theme::strip_click_action();
        let bar = playing_bar();
        let right = [Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Right,
        ))];
        for (action, clicks) in [
            (StripClickAction::GoToQueue, 1),
            (StripClickAction::DoNothing, 0),
        ] {
            crate::theme::set_strip_click_action(action);
            for room in key_rooms() {
                let body = card_body(room);
                let song = if room == WIDE {
                    Point::new(20.0, 44.0)
                } else {
                    let top = room.group_top(&body) + body.above_the_rows();
                    Point::new(body.padding + 8.0, top + 10.0)
                };
                let sent = |events: &[Event], at| {
                    run(&renderer, keyed(&bar, room, NO_KEYS), true, events, at).0
                };
                let clicked = |sent: Vec<PlayerBarMessage>| {
                    sent.iter()
                        .filter(|message| matches!(message, PlayerBarMessage::StripClicked))
                        .count()
                };
                assert_eq!(clicked(sent(&click(), song)), clicks, "{action:?} {room:?}");
                assert!(
                    matches!(
                        sent(&right, song)[..],
                        [PlayerBarMessage::SetOpenMenu(Some(OpenMenu::Context {
                            id: ContextMenuId::CoverCardSong,
                            ..
                        }))]
                    ),
                    "{room:?}"
                );
                if room == WIDE {
                    let after = Point::new(300.0, song.y);
                    assert_eq!(clicked(sent(&click(), after)), 0, "past the text");
                }
            }
        }
        crate::theme::set_strip_click_action(was);
    }

    /// The small mode keys stand on the artist's line, under a title that can
    /// be as wide as the card: a press between two of them, or a hair beside
    /// one, runs nothing.
    #[tokio::test]
    async fn a_slip_off_a_small_mode_key_runs_no_click_action() {
        let renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let was = crate::theme::strip_click_action();
        crate::theme::set_strip_click_action(
            nokkvi_data::types::player_settings::StripClickAction::GoToQueue,
        );
        let mut bar = playing_bar();
        bar.track_title = "A Title Long Enough To Run Under Every Key There Is".to_owned();
        bar.track_artist = "An Artist With a Long Name As Well".to_owned();
        for room in [
            CardRoom::Cover(Size::new(420.0, 420.0)),
            super::super::in_pane(Size::new(400.0, 132.0)).0,
            super::super::in_pane(Size::new(300.0, 132.0)).0,
        ] {
            let [first, second] = [0, 1].map(|n| seat(room, n));
            let half = (second.x - first.x - SMALL_KEY_GAP) / 2.0;
            for at in [
                Point::new(first.x + half + SMALL_KEY_GAP / 2.0, first.y),
                Point::new(first.x - half - 2.0, first.y),
                Point::new(first.x, first.y + SMALL_KEY.height / 2.0 + 1.0),
                Point::new(first.x, first.y - SMALL_KEY.height / 2.0 - 1.0),
            ] {
                let data = keyed(&bar, room, CoverCardKeys::All);
                let sent = run(&renderer, data, true, &click(), at).0;
                assert!(sent.is_empty(), "{room:?} at {at:?}: {sent:?}");
            }
        }
        crate::theme::set_strip_click_action(was);
    }

    /// Each of the song's lines is a button as wide as its own text: the blank
    /// after a short artist under a long title is none, and a press while a
    /// menu is open closes it and does nothing else. Also a menu that is open
    /// in name only, whose row has left the list: the song would stay dead.
    #[tokio::test]
    async fn the_song_is_pressed_on_its_own_words() {
        let renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let was = crate::theme::strip_click_action();
        crate::theme::set_strip_click_action(
            nokkvi_data::types::player_settings::StripClickAction::GoToQueue,
        );
        let mut bar = playing_bar();
        bar.track_title = "A Title Far Longer Than That".to_owned();
        bar.track_artist = "Air".to_owned();
        for room in key_rooms() {
            let body = card_body(room);
            let top = if room == WIDE {
                52.0 - body.m.song_row / 2.0
            } else {
                room.group_top(&body) + body.above_the_rows()
            };
            let title = Point::new(body.padding + 90.0, top + 10.0);
            let artist = Point::new(body.padding + 6.0, top + body.m.song_row - 8.0);
            let blank = Point::new(body.padding + 90.0, artist.y);
            for (at, menu_open, clicks) in [
                (title, false, 1),
                (artist, false, 1),
                (blank, false, 0),
                (title, true, 0),
                (artist, true, 0),
            ] {
                let data = CoverCardData {
                    menu_open,
                    ..keyed(&bar, room, NO_KEYS)
                };
                let sent = run(&renderer, data, true, &click(), at).0;
                let clicked = sent
                    .iter()
                    .filter(|message| matches!(message, PlayerBarMessage::StripClicked))
                    .count();
                assert_eq!(clicked, clicks, "{room:?} at {at:?}, menu {menu_open}");
                let closed = matches!(sent[..], [PlayerBarMessage::SetOpenMenu(None)]);
                assert_eq!(closed, menu_open, "{room:?} at {at:?}: {sent:?}");
            }
        }
        crate::theme::set_strip_click_action(was);
    }

    /// The mode a press sent, by the message the bar's button for it sends.
    fn toggled(sent: &[PlayerBarMessage]) -> Vec<&'static str> {
        use PlayerBarMessage as M;
        sent.iter()
            .filter_map(|message| match message {
                M::ToggleConsume => Some("consume"),
                M::ToggleAutoplay => Some("autoplay"),
                M::ToggleCrossfade => Some("crossfade"),
                M::ToggleBitPerfect => Some("bit-perfect"),
                M::ToggleEq => Some("eq"),
                M::CycleVisualization => Some("visualizer"),
                M::ToggleSoundEffects => Some("sfx"),
                M::ToggleLyrics => Some("lyrics"),
                _ => None,
            })
            .collect()
    }

    const SEATS: [&str; 8] = [
        "consume",
        "autoplay",
        "crossfade",
        "bit-perfect",
        "eq",
        "visualizer",
        "sfx",
        "lyrics",
    ];

    /// Each of the eight keys sends its mode's own message, once, in every
    /// shape of card, and nothing else.
    #[tokio::test]
    async fn each_mode_key_presses_its_mode() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        for room in key_rooms() {
            for (n, mode) in SEATS.into_iter().enumerate() {
                let data = keyed(&bar, room, CoverCardKeys::All);
                let (sent, _) = run(&renderer, data, true, &click(), seat(room, n));
                assert_eq!(toggled(&sent), [mode], "seat {n} in {room:?}: {sent:?}");
                assert_eq!(sent.len(), 1, "{sent:?}");
            }
        }
    }

    /// Under the pointer no key moves: a press on any point of a key hits
    /// the same mode after others went off and came on, in every shape of
    /// card, beside the small cover (where a fifth opens the second column)
    /// and on the artist's line, where the keys end at the right.
    #[tokio::test]
    async fn no_held_key_moves_for_one_that_goes_or_comes() {
        use crate::widgets::player_bar::{HeldKeys, lit_card_modes};
        let renderer = software_renderer().await;
        let mut before = playing_bar();
        before.is_consume_mode = true;
        before.crossfade_enabled = true;
        before.sound_effects_enabled = true;
        let stood = HeldKeys::new(lit_card_modes(&before));
        let mut after = playing_bar();
        after.is_consume_mode = true;
        after.sound_effects_enabled = true;
        after.autoplay_enabled = true;
        after.eq_enabled = true;
        let mut held = stood.clone();
        held.admit(lit_card_modes(&after));
        for room in key_rooms() {
            let body = card_body(room);
            let rows_top = room.group_top(&body) + body.above_the_rows();
            let beside = key_spot(&body, super::KEYS_AND_DOTS) == KeySpot::Beside;
            let (title, artist) = song_lines_split(body.m);
            let key = key_size(body.m).height;
            let lines: Vec<f32> = if beside {
                (0..COLUMN_KEYS)
                    .map(|n| rows_top + key / 2.0 + n as f32 * (key + KEY_GAP))
                    .collect()
            } else {
                vec![rows_top + title + artist / 2.0]
            };
            let width = match room {
                CardRoom::Cover(_) | CardRoom::PlainCover(_) => card_size_in(room).width,
                CardRoom::Pane { size, .. } => size.width,
            };
            let at = |bar, held, point| {
                let data = CoverCardData {
                    keys: card_mode_keys(bar, CoverCardKeys::OnlyActive, Some(held)),
                    ..keyed(bar, room, CoverCardKeys::OnlyActive)
                };
                toggled(&run(&renderer, data, true, &click(), point).0)
            };
            let (mut found, mut came) = (Vec::new(), Vec::new());
            for y in lines {
                for x in (0..width as usize).step_by(4) {
                    let point = Point::new(x as f32 + 0.5, y);
                    let was = at(&before, &stood, point);
                    let is = at(&after, &held, point);
                    if was.is_empty() {
                        came.extend(is);
                    } else {
                        assert_eq!(is, was, "{room:?} at {point:?}");
                        found.extend(was);
                    }
                }
            }
            for list in [&mut found, &mut came] {
                list.sort_unstable();
                list.dedup();
            }
            assert_eq!(found, ["consume", "crossfade", "sfx"], "{room:?}");
            assert_eq!(came, ["autoplay", "eq"], "{room:?}");
        }
    }

    /// The card says when the pointer comes onto it and when it leaves, once
    /// each; the space between two keys is the card too.
    #[tokio::test]
    async fn the_card_says_when_the_pointer_comes_and_goes() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        for room in key_rooms() {
            let seen = hovers(
                &renderer,
                keyed(&bar, room, CoverCardKeys::OnlyActive),
                &[
                    seat(room, 0),
                    seat(room, 1),
                    Point::new(3.0, 3.0),
                    Point::new(-20.0, -20.0),
                    seat(room, 0),
                ],
            );
            assert_eq!(seen, [true, false, true], "{room:?}");
        }
    }

    /// On a station the keys that do nothing take no press; the others work.
    #[tokio::test]
    async fn a_station_leaves_the_queues_keys_inert() {
        let renderer = software_renderer().await;
        let mut bar = playing_bar();
        bar.is_radio = true;
        bar.radio_name = Some("A Station".to_owned());
        for room in key_rooms() {
            let working: Vec<_> = (0..8)
                .flat_map(|n| {
                    let data = keyed(&bar, room, CoverCardKeys::All);
                    toggled(&run(&renderer, data, true, &click(), seat(room, n)).0)
                })
                .collect();
            assert_eq!(
                working,
                ["crossfade", "bit-perfect", "eq", "visualizer", "sfx"],
                "{room:?}"
            );
        }
    }

    /// The wheel on a key sets the volume and a right press reaches the menu
    /// around the card, as on the docked bar's mode buttons.
    #[tokio::test]
    async fn the_wheel_and_the_right_button_pass_over_the_mode_keys() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
        for room in key_rooms() {
            let on_key = |event| {
                let data = keyed(&bar, room, CoverCardKeys::All);
                run(&renderer, data, true, &[event], seat(room, 1))
            };
            let (sent, _) = on_key(Event::Mouse(mouse::Event::WheelScrolled { delta }));
            assert_eq!(
                volume_steps(&sent),
                [crate::widgets::volume_slider::wheel_step(delta)],
                "{room:?}"
            );
            let right = mouse::Event::ButtonPressed(mouse::Button::Right);
            let (sent, captured) = on_key(Event::Mouse(right));
            assert!(sent.is_empty() && captured == [false], "{room:?}: {sent:?}");
        }
    }

    /// The wheel over the UI Sounds key sets the sounds' own volume while they
    /// are on, once and not the music's too: the card has no second slider, as
    /// the docked bar has. Off, as with the bar's slider gone, it is the card's.
    #[tokio::test]
    async fn the_wheel_over_ui_sounds_sets_their_volume_while_they_are_on() {
        let renderer = software_renderer().await;
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
        let step = crate::widgets::volume_slider::wheel_step(delta);
        let sfx = SEATS.iter().position(|mode| *mode == "sfx").unwrap();
        let mut bar = playing_bar();
        for room in key_rooms() {
            for (seat_no, on) in (0..8).flat_map(|n| [(n, true), (n, false)]) {
                bar.sound_effects_enabled = on;
                let data = keyed(&bar, room, CoverCardKeys::All);
                let wheel = [Event::Mouse(mouse::Event::WheelScrolled { delta })];
                let (sent, _) = run(&renderer, data, true, &wheel, seat(room, seat_no));
                let sounds = seat_no == sfx && on;
                assert!(
                    match sent[..] {
                        [PlayerBarMessage::ScrollSfxVolume(by)] => sounds && by == step,
                        [PlayerBarMessage::ScrollVolume(by)] => !sounds && by == step,
                        _ => false,
                    },
                    "seat {seat_no}, sounds on: {on}, {room:?}: {sent:?}"
                );
            }
        }
    }

    /// Nothing else on the card says the wheel does it, so the key's tooltip
    /// does, while it does.
    #[test]
    fn the_ui_sounds_key_says_that_the_wheel_sets_their_volume() {
        let mut bar = playing_bar();
        for on in [true, false] {
            bar.sound_effects_enabled = on;
            let keys = card_mode_keys(&bar, CoverCardKeys::All, None);
            let said = keys
                .standing
                .iter()
                .filter(|key| key.tip.contains("Scroll"));
            assert_eq!(said.count(), usize::from(on), "sounds on: {on}");
        }
    }

    /// The transport stays under the pointer: a press where a card with no
    /// key has play, previous and next hits them beside eight keys too.
    #[tokio::test]
    async fn play_stays_where_it_is_beside_the_mode_keys() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        for room in key_rooms() {
            let body = card_body(room);
            let left = Body::rows_inset(body.padding);
            let y = if room == WIDE {
                52.0
            } else {
                room.group_top(&body) + body.above_the_rows() + body.m.rows_height()
                    - body.m.transport_row / 2.0
            };
            let play = if room == WIDE {
                room.size().width / 2.0
            } else {
                left + body.rows() / 2.0
            };
            let step = body.m.play / 2.0 + TRANSPORT_GAP + body.m.skip / 2.0;
            for keys in [NO_KEYS, CoverCardKeys::All] {
                let press = |x| {
                    let data = keyed(&bar, room, keys);
                    run(&renderer, data, true, &click(), Point::new(x, y)).0
                };
                assert!(matches!(press(play)[..], [PlayerBarMessage::Play]));
                assert!(matches!(
                    press(play - step)[..],
                    [PlayerBarMessage::PrevTrack]
                ));
                assert!(matches!(
                    press(play + step)[..],
                    [PlayerBarMessage::NextTrack]
                ));
            }
        }
    }

    /// While a song plays the same button pauses it.
    #[tokio::test]
    async fn the_cards_button_pauses_a_song_that_plays() {
        let renderer = software_renderer().await;
        let mut bar = playing_bar();
        for (playing, says) in [(false, "Play"), (true, "Pause")] {
            bar.playback_playing = playing;
            // The wide card's transport is in its middle.
            let card = cover_card(keyed(&bar, WIDE, NO_KEYS));
            let mut hand = crate::test_helpers::Hand::new(&renderer, card, (1274.0, 132.0));
            let sent = hand.down(None);
            assert!(sent.iter().any(|m| format!("{m:?}") == says), "{sent:?}");
        }
    }

    /// With every mode on a key the three dots go, and the heart moves up to
    /// the rows' end; a narrow card keeps them for shuffle and repeat.
    #[tokio::test]
    async fn the_three_dots_go_with_the_modes_in_them() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        let opened = |room: CardRoom, keys| {
            let body = card_body(room);
            let size = room.size();
            let size = match room {
                CardRoom::Cover(_) | CardRoom::PlainCover(_) => card_size_in(room),
                CardRoom::Pane { .. } => size,
            };
            let taken = if keys == CoverCardKeys::All
                && key_spot(&body, super::ALL_KEYS) == KeySpot::Beside
            {
                keys_width(2)
            } else {
                0.0
            };
            let at = if room == WIDE {
                Point::new(size.width - 139.0, 52.0)
            } else {
                Point::new(
                    size.width
                        - Body::rows_inset(body.padding)
                        - body.beside()
                        - taken
                        - KEBAB_WIDTH / 2.0,
                    room.group_top(&body) + body.above_the_rows() + 10.0,
                )
            };
            let (sent, _) = run(&renderer, keyed(&bar, room, keys), true, &click(), at);
            sent.iter().any(|message| {
                matches!(
                    message,
                    PlayerBarMessage::SetOpenMenu(Some(OpenMenu::PlayerModes))
                )
            })
        };
        for room in key_rooms() {
            assert!(opened(room, NO_KEYS), "{room:?}");
            assert_eq!(opened(room, CoverCardKeys::All), room.narrow(), "{room:?}");
            assert_eq!(
                has_modes_menu(room, CoverCardKeys::All, false),
                room.narrow()
            );
            assert!(!has_modes_menu(room, CoverCardKeys::All, true), "a station");
        }
    }

    /// The seats of a short card with a song, and its size.
    fn short_seats(width: f32) -> (CardRoom, Seats) {
        let room = short_room(width, false);
        let body = card_body(room);
        let extras = Extras {
            keys: false,
            dots: true,
            app_menu: false,
        };
        let holds = Holds {
            stars: stars_fit(&body, extras, 0.0),
            song: true,
            extras,
            small_keys: false,
        };
        (room, Seats::new(&body, room.group_top(&body), holds, 0.0))
    }

    /// With a key for every mode picked, a short card still has its three dots
    /// at every width: they are the only way to the modes there.
    #[tokio::test]
    async fn a_short_cards_dots_open_the_modes_whatever_the_setting() {
        let renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let bar = playing_bar();
        for width in [234.0, 320.0, 500.0, 600.0, 700.0, 1100.0] {
            let (room, seats) = short_seats(width);
            for keys in [CoverCardKeys::All, CoverCardKeys::OnlyActive, NO_KEYS] {
                let card = keyed(&bar, room, keys);
                let (sent, _) = run(&renderer, card, true, &click(), seats.dots.center());
                assert!(
                    sent.iter().any(|message| matches!(
                        message,
                        PlayerBarMessage::SetOpenMenu(Some(OpenMenu::PlayerModes))
                    )),
                    "{width} on {keys}: {sent:?}"
                );
            }
        }
    }

    /// The heart is on a short card from its own step on, and stars the song;
    /// what a narrower card has no room for takes no press and no wheel
    /// anywhere on it.
    #[tokio::test]
    async fn a_short_card_answers_for_what_it_shows_alone() {
        let renderer = software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let bar = playing_bar();
        for (width, heart, volume) in [
            (320.0, false, false),
            (384.0, true, false),
            (500.0, true, false),
            (600.0, true, true),
            (1100.0, true, true),
        ] {
            let (room, seats) = short_seats(width);
            assert_eq!(seats.heart.width > 0.0, heart, "{width}");
            let (mut starred, mut volumes, mut rated) = (0, 0, 0);
            for x in (4..width as u16).step_by(8) {
                for y in (4..72_u16).step_by(8) {
                    let at = Point::new(f32::from(x), f32::from(y));
                    let card = keyed(&bar, room, NO_KEYS);
                    let (sent, _) = run(&renderer, card, true, &click(), at);
                    starred += stars(&sent);
                    for message in &sent {
                        let said = format!("{message:?}");
                        volumes += usize::from(said.starts_with("Volume"));
                        rated += usize::from(said.contains("Rat"));
                    }
                }
            }
            assert_eq!(starred > 0, heart, "{width}: the heart");
            assert_eq!(volumes > 0, volume, "{width}: the volume");
            assert_eq!(rated, 0, "{width}: the stars");
        }
    }

    /// A hidden card is inert (its layer's `PointerGate`): the wheel over
    /// where it sits reaches the cover, not the volume.
    #[tokio::test]
    async fn the_wheel_over_a_hidden_card_sets_nothing() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let Body { padding, .. } = card_body(CardRoom::Cover(cover));
        assert!(
            volume_steps(&wheel_at(
                &renderer,
                cover,
                false,
                Point::new(padding + 30.0, padding + 10.0)
            ))
            .is_empty()
        );
    }
}

/// A cover fades in over the one before it, which stays whole under it,
/// and the glyph shows only where no picture does.
#[test]
fn a_new_cover_fades_in_over_the_last_one() {
    let picture = || {
        Some(CardPictures {
            ground: image::Handle::from_rgba(1, 1, vec![0; 4]),
            tile: image::Handle::from_rgba(1, 1, vec![0; 4]),
        })
    };
    let drawn = |under, over| {
        let cover = CardCover {
            under,
            over,
            shown: 0.25,
            station: false,
        };
        (cover.under_shown(), cover.glyph_shown())
    };
    assert_eq!(drawn(picture(), picture()), (1.0, 0.0));
    assert_eq!(drawn(None, picture()).1, 0.75, "the first cover");
    assert_eq!(drawn(picture(), None), (0.75, 0.25), "no cover follows");
    assert_eq!(drawn(None, None).1, 1.0);
}

/// The text takes the theme's main colour on a picture, its own tiers on
/// the other grounds.
#[test]
fn the_small_text_is_brighter_on_a_picture() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    assert_eq!(Ink::on(TINTED, CardGround::Theme).small, theme::fg2());
    assert_eq!(
        Ink::on(CoverCardSurface::Theme, CardGround::Theme).dimmed,
        theme::fg4()
    );
    let frosted = Ink::on(CoverCardSurface::Frosted, CardGround::Frosted);
    assert_eq!(frosted.small, cover_frost::small_ink(theme::fg0()));
    assert_eq!(frosted.main, theme::fg0());
}

/// The playhead shows on every frosted card. Under dark text (most themes'
/// light palettes) the ground is about as light as the accent, so the played
/// part takes the text's own colour, which the ground is made for: 4.5:1 on
/// the darkest ground a cover can leave, and plainly apart from the track
/// under it. Under light text the accent stays.
#[test]
fn the_played_part_shows_on_every_frost() {
    let mut dark_text = 0;
    for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
        let ink = Ink::on_frost(theme.fg0);
        let Some(played) = ink.played else {
            assert!(cover_frost::ink_is_light(theme.fg0), "{name}/{mode}");
            assert_eq!(ink.unplayed.a, 0.20, "{name}/{mode}");
            continue;
        };
        dark_text += 1;
        let ground = cover_frost::brightest_ground(ink.small);
        let over = |ink: Color| ground::drawn_on(ground, ink);
        let reads = theme::contrast_ratio(over(played), ground);
        assert!(reads >= 4.5, "{name}/{mode}: {reads:.2} on the ground");
        let apart = theme::contrast_ratio(over(played), over(ink.unplayed));
        assert!(apart >= 2.5, "{name}/{mode}: {apart:.2} from the track");
    }
    assert!(dark_text > 10, "{dark_text} palettes");
}

/// ... and on the plain card, whose played part is the accent: with every
/// shipped palette's own on the theme's surface and on a cover's tint, and with
/// the grey one of a grey cover. The usual track stays wherever the accent
/// stands clear of it.
#[test]
fn the_played_part_shows_on_every_plain_card() {
    let tint = |ink: Color, rgb: [u8; 3]| {
        let cover = ::image::RgbImage::from_pixel(64, 64, ::image::Rgb(rgb));
        crate::update::cover_card::frost_toward(&cover.into(), ink)
    };
    let (mut usual, mut fallback) = (0, 0);
    for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
        let on_dark = cover_frost::ink_is_light(theme.fg0);
        // The least the played part has, on a dark card and on a light one.
        let least = if on_dark { 1.5 } else { 1.25 };
        let mut grounds = vec![("the theme's", theme.bg1)];
        for (cover, rgb) in [
            ("a grey cover's", [128, 128, 128]),
            ("a muted green one's", [96, 110, 90]),
            ("a teal one's", [30, 160, 150]),
            ("a red one's", [200, 30, 40]),
        ] {
            grounds.push((cover, tint(theme.fg0, rgb)));
        }
        for (whose, ground) in grounds {
            for played in [theme.accent_bright, Color::from_rgb8(132, 132, 132)] {
                let a = ground::plain_track(played, theme.fg0, [ground; 2]);
                let apart = |a: f32| {
                    let track = ground::drawn_on(ground, Color { a, ..theme.fg0 });
                    theme::contrast_ratio(played, track)
                };
                let at = format!("{name}/{mode} on {whose}: {:.2} at {a}", apart(a));
                let first = if on_dark { 0.38 } else { 0.20 };
                assert_eq!(
                    a == first,
                    apart(first) >= 1.5 || apart(a) == apart(first),
                    "{at}"
                );
                if played == theme.accent_bright {
                    assert!(apart(a) >= least, "{at}");
                }
                usual += usize::from(a == first);
                fallback += usize::from(a != first);
            }
        }
    }
    assert!(
        usual > 100 && fallback > 20,
        "{usual} usual, {fallback} not"
    );
}

/// Between two covers a Tinted card is on the theme's surface for a moment: its
/// track has one tone through a change of song, whatever the covers.
#[test]
fn the_track_keeps_its_tone_from_cover_to_cover() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut blinks = Vec::new();
    for stem in nokkvi_data::services::theme_loader::builtin_theme_stems() {
        crate::theme::wear_builtin_theme(stem);
        let bare = Ink::on(TINTED, CardGround::Theme).unplayed.a;
        for rgb in [
            [128, 128, 128],
            [30, 160, 150],
            [200, 30, 40],
            [220, 200, 40],
            [180, 40, 200],
            [40, 60, 200],
            [250, 250, 250],
            [5, 5, 5],
        ] {
            let cover = ::image::RgbImage::from_pixel(64, 64, ::image::Rgb(rgb));
            let color = crate::update::cover_card::frost_toward(&cover.into(), theme::fg0());
            let tinted = Ink::on(TINTED, CardGround::Tinted { color, shown: 1.0 });
            if tinted.unplayed.a != bare {
                blinks.push(format!("{stem} {rgb:?}"));
            }
        }
    }
    crate::theme::reload_theme();
    assert!(blinks.is_empty(), "{blinks:#?}");
}

/// The usual track stays only where the played part shows on both grounds a
/// card has: the theme's surface and the cover's tint.
#[test]
fn the_track_goes_by_both_grounds_of_a_card() {
    let grey = |c: u8| Color::from_rgb8(c, c, c);
    let track = |grounds| ground::plain_track(grey(132), Color::WHITE, grounds);
    assert_eq!(track([grey(0), grey(0)]), 0.38);
    assert_eq!(track([grey(0), grey(60)]), 0.20);
    assert_eq!(track([grey(60), grey(0)]), 0.20);
}

/// A song's seek row counts down what is left; with nothing loaded it
/// reads 0:00 at both ends, as the docked bar does (it read -0:00).
#[test]
fn the_remaining_time_counts_down_a_song_and_reads_0_00_with_none() {
    assert_eq!(remaining_time(20, 200), "-3:00");
    assert_eq!(remaining_time(0, 0), "0:00");
}

/// Previous and next are dimmed while there is nothing to skip to (no
/// queue, no station), by the docked bar's own rule.
#[test]
fn the_skip_buttons_are_lit_by_the_bars_rule() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut bar = widgets::player_bar::mode_descriptor_tests::sample_data();
    let ink = Ink::on(TINTED, CardGround::Theme);
    assert!(!widgets::player_bar::skip_buttons_lit(&bar));
    assert_eq!(skip_color(&bar, ink), theme::fg4(), "dimmed");
    bar.has_queue = true;
    assert!(widgets::player_bar::skip_buttons_lit(&bar));
    assert_eq!(skip_color(&bar, ink), theme::fg0(), "lit");
    bar.has_queue = false;
    bar.is_radio = true;
    assert!(widgets::player_bar::skip_buttons_lit(&bar));
    assert_eq!(skip_color(&bar, ink), theme::fg0(), "a station");
}

#[test]
fn a_small_cover_takes_the_shorter_card() {
    // 2 x 12 padding + 36 + 20 + 40 + 2 x 6 against 2 x 16 + 42 + 20 + 48
    // + 2 x 8, and 2 x 15 where the small cover spreads the rows: a third of
    // a 372 px cover, not two fifths.
    assert_eq!(card_size(square(372.0)).height, 132.0);
    assert_eq!(card_size(square(480.0)).height, 158.0);
    assert_eq!(card_size(square(712.0)).height, 172.0);
}

/// Over its cover only where the cover sits above the controls and the
/// setting asks for it; behind the controls everywhere else.
#[test]
fn the_visualizer_goes_over_the_cover_only_on_a_stacked_card() {
    use super::visualizer::Spot;
    let spot = |over_cover: bool, pane: Size| {
        let viz = card_visualizer(over_cover);
        viz.spot(card_body(in_pane(pane).0).tile)
    };
    let (tall, short) = (Size::new(480.0, 640.0), Size::new(602.0, 132.0));
    let wide = Size::new(760.0, 300.0);
    assert_eq!(spot(true, tall), Some(Spot::OverCover));
    assert_eq!(spot(false, tall), Some(Spot::Behind));
    for pane in [short, wide] {
        assert_eq!(spot(true, pane), Some(Spot::Behind), "{pane:?}");
    }
}

/// Scope and MilkDrop fill a picture: on the card's cover wherever it is, and
/// nowhere in a card that has no room for one.
#[test]
fn scope_and_milkdrop_keep_to_the_cards_cover() {
    use super::visualizer::Spot;
    use crate::widgets::visualizer::VisualizationMode;
    for mode in [VisualizationMode::Scope, VisualizationMode::Milkdrop] {
        let viz = CardVisualizer {
            mode,
            ..card_visualizer(false)
        };
        for tile in [Tile::above(300.0), Tile::beside(108.0)] {
            assert_eq!(viz.spot(Some(tile)), Some(Spot::OverCover));
        }
        assert_eq!(viz.spot(None), None);
    }
}

fn card_visualizer(over_cover: bool) -> CardVisualizer {
    CardVisualizer {
        viz: widgets::visualizer::visualizer(
            32,
            crate::visualizer_config::create_shared_config(),
            std::sync::Arc::default(),
        ),
        mode: widgets::visualizer::VisualizationMode::Bars,
        height_percent: 0.7,
        over_cover,
        colors: vec![Color::WHITE],
        scale: 1.0,
        shown: 1.0,
    }
}

/// MilkDrop covers the card's cover to its edge; the Scope, drawn on that
/// cover, keeps inside the rim and round corners.
#[test]
fn milkdrop_takes_the_whole_cover() {
    use crate::widgets::visualizer::VisualizationMode;
    let inset = |mode, radius| {
        CardVisualizer {
            mode,
            ..card_visualizer(true)
        }
        .picture_inset(radius)
    };
    for radius in [0.0, 14.0] {
        assert_eq!(inset(VisualizationMode::Milkdrop, radius), 0.0);
        assert!(inset(VisualizationMode::Scope, radius) >= 1.0);
    }
    assert!(inset(VisualizationMode::Scope, 14.0) > 4.0);
}

/// The Scope's figures are left out by the size it is drawn at, which a wide
/// card pane makes up to twice the card's own.
#[test]
fn a_scope_is_a_miniature_by_the_size_it_is_drawn_at() {
    let mut viz = card_visualizer(true);
    assert!(viz.is_miniature(224.0));
    assert!(!viz.is_miniature(260.0));
    viz.scale = 2.0;
    assert!(viz.is_miniature(110.0));
    assert!(!viz.is_miniature(140.0), "a wide pane's cover");
}

/// White bars leave light small text its contrast; dark ones, which cost it
/// none, still stay under the cap. Frosted's bars are dimmed too, but show.
#[test]
fn bars_behind_the_controls_are_dimmed_as_far_as_the_text_needs() {
    use super::visualizer::{LEAST_SHARE, MOST_SHARE, legible_share};
    let ground = Color::from_rgb8(0x19, 0x22, 0x21);
    let tinted = CardGround::Tinted {
        color: ground,
        shown: 1.0,
    };
    let small = cover_frost::small_ink(Color::from_rgb8(0xe7, 0xec, 0xeb));
    let share = legible_share(tinted, &[Color::WHITE], small);
    assert!((LEAST_SHARE..0.5).contains(&share), "{share}");
    let under = Color::from_rgb(
        ground.r + (1.0 - ground.r) * share,
        ground.g + (1.0 - ground.g) * share,
        ground.b + (1.0 - ground.b) * share,
    );
    assert!(cover_frost::small_text_contrast(under, small) >= cover_frost::SMALL_TEXT_CONTRAST);
    assert_eq!(legible_share(tinted, &[Color::BLACK], small), MOST_SHARE);
    let frosted = legible_share(CardGround::Frosted, &[Color::WHITE], small);
    assert!((LEAST_SHARE..0.5).contains(&frosted), "{frosted}");
    // There the text may go down to 3:1 and no further.
    let picture = cover_frost::brightest_ground(small);
    let over = |share: f32| {
        let mix = |g: f32| g + (1.0 - g) * share;
        let under = Color::from_rgb(mix(picture.r), mix(picture.g), mix(picture.b));
        cover_frost::small_text_contrast(under, small)
    };
    assert!(frosted > LEAST_SHARE && over(frosted) >= 3.0, "{frosted}");
}

/// Behind the controls the visualizer leaves out what adds light over the
/// text, takes the text's share and knows the size it is drawn at; on the
/// card's cover it is whole.
#[test]
fn the_visualizer_is_plain_behind_the_controls_alone() {
    use super::visualizer::Spot;
    use crate::visualizer_config::{ThemeBarColors, VisualizerConfig};
    let mut card = card_visualizer(false);
    card.scale = 2.0;
    let mut cfg = VisualizerConfig::default();
    (cfg.bloom, cfg.crt) = (true, 0.5);
    let params = |spot| {
        card.sized(spot, Size::new(600.0, 200.0), 580.0, 0.25)
            .build_shader_params(&cfg, &ThemeBarColors::default())
    };
    let (behind, over) = (params(Spot::Behind), params(Spot::OverCover));
    assert!(!behind.bloom_enabled && over.bloom_enabled);
    assert_eq!((behind.crt, over.crt), (0.0, 0.5));
    assert_eq!((behind.scene_strength, behind.drawn_scale), (0.25, 2.0));
}

/// The small text never reads worse for the visualizer behind it: the ink
/// it takes there is the card's own wherever that is the stronger one.
#[test]
fn the_ink_over_the_bars_reads_at_least_as_well_as_the_cards_own() {
    let mut dimmer = Vec::new();
    for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
        let read = |ink| cover_frost::small_text_contrast(theme.bg1, ink);
        let (own, over_bars) = (
            read(theme.fg2),
            read(small_over_bars(theme.fg2, theme.fg0, theme.bg1)),
        );
        if over_bars < own {
            dimmer.push(format!("{name}/{mode}: {own:.2} -> {over_bars:.2}"));
        }
    }
    assert!(
        dimmer.is_empty(),
        "{}:\n{}",
        dimmer.len(),
        dimmer.join("\n")
    );
}

/// Every shipped theme's own bars, behind a Theme card's controls.
#[test]
fn the_small_text_reads_over_the_bars_on_every_theme() {
    use super::visualizer::{LEAST_SHARE, legible_share};
    for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
        let file = nokkvi_data::services::theme_loader::load_builtin_theme(&name).unwrap();
        let palette = if mode == "light" {
            &file.light
        } else {
            &file.dark
        };
        let viz = &palette.visualizer;
        let colors: Vec<Color> = viz
            .bar_gradient_colors
            .iter()
            .chain(&viz.peak_gradient_colors)
            .filter_map(|hex| crate::theme_config::parse_hex_color(hex))
            .collect();
        assert!(!colors.is_empty(), "{name}/{mode}");
        let small = small_over_bars(theme.fg2, theme.fg0, theme.bg1);
        let ground = CardGround::Tinted {
            color: theme.bg1,
            shown: 1.0,
        };
        let share = legible_share(ground, &colors, small);
        for bar in colors {
            let mix = |g: f32, b: f32| g + (b - g) * share;
            let under = Color::from_rgb(
                mix(theme.bg1.r, bar.r),
                mix(theme.bg1.g, bar.g),
                mix(theme.bg1.b, bar.b),
            );
            let contrast = cover_frost::small_text_contrast(under, small);
            // A palette with no contrast to spare keeps the least of its bars.
            let floor = if share > LEAST_SHARE {
                cover_frost::SMALL_TEXT_CONTRAST
            } else {
                3.5
            };
            assert!(contrast >= floor, "{name}/{mode}: {contrast:.2} at {share}");
        }
    }
}
