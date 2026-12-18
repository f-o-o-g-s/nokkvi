//! The card widget's tests: its sizes, steps and place on a cover and in a
//! pane, the fade and the ink, and the card laid out on the software renderer
//! (`on_screen`: the wheel, the heart, a drag across a step).

use iced::Point;
use nokkvi_data::types::player_settings::RoundedMode;

use super::*;
use crate::theme::RoundedModeGuard;

const TINTED: CoverCardSurface = CoverCardSurface::Tinted;

impl CardRoom {
    /// A wide pane, at the card's own size.
    const fn pane(size: Size) -> Self {
        Self::Pane {
            size,
            stacked: false,
        }
    }

    const fn size(self) -> Size {
        match self {
            Self::Cover(size) | Self::Pane { size, .. } => size,
        }
    }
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

#[test]
fn the_side_margin_and_the_gutter_follow_the_cover() {
    assert_eq!(card_margin(300.0), 16.0);
    assert_eq!(card_margin(600.0), 24.0);
    assert_eq!(card_margin(1200.0), 32.0);
    assert_eq!(card_gutter(square(300.0), TINTED), 16.0);
    assert!((card_gutter(square(712.0), TINTED) - 35.6).abs() < 0.01);
    assert_eq!(card_gutter(square(1200.0), TINTED), 40.0);
}

/// A strip of a cover along the window's bottom (1587 x 160 on the
/// owner's 712 px window) takes the compact rows and the tight padding,
/// and gutters cut to what is left: the card sits on it rather than
/// floating over it and the list above.
#[test]
fn a_short_wide_cover_takes_the_compact_card_with_tighter_gutters() {
    let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
    assert!(card_fits(strip.size()));
    assert_eq!(card_size(strip.size(), TINTED).height, 132.0);
    assert_eq!(card_size(strip.size(), TINTED).width, CARD_MAX_WIDTH);
    let card = card_rect(strip, CoverCardPosition::Bottom, TINTED);
    assert!((card.y - (strip.y + 14.0)).abs() < 0.01, "{card:?}");
    assert!(card.y + card.height <= strip.y + strip.height);
    // Shorter than the compact card and the least gutters: no room.
    assert!(!card_fits(Size::new(
        1587.0,
        132.0 + 2.0 * CARD_MIN_GUTTER - 1.0
    )));
    // A tall cover keeps the full card and its usual gutter.
    assert_eq!(card_size(Size::new(1587.0, 712.0), TINTED).height, 158.0);
    assert_eq!(card_gutter(Size::new(1587.0, 712.0), TINTED), 40.0);
}

/// On the owner's 712 px cover the Frosted card is the mock-up's: 616 x
/// 172 with a 140 px cover as tall as the rows, where Tinted's stays 520
/// x 158 with no small cover.
#[test]
fn the_frosted_card_has_a_small_cover_as_tall_as_its_rows() {
    let cover = square(712.0);
    let body = card_body(CardRoom::Cover(cover), CoverCardSurface::Frosted);
    assert_eq!(
        card_size(cover, CoverCardSurface::Frosted),
        Size::new(616.0, 172.0)
    );
    assert_eq!(body.tile, Some(Tile::beside(140.0)));
    assert_eq!(body.slider, Some(FROSTED_VOLUME_LENGTH));
    for surface in [CoverCardSurface::Tinted, CoverCardSurface::Theme] {
        let body = card_body(CardRoom::Cover(cover), surface);
        assert_eq!(card_size(cover, surface), Size::new(520.0, 158.0));
        assert_eq!((body.tile, body.slider), (None, Some(VOLUME_LENGTH)));
    }
}

/// The small cover gives way before the controls do: under 598 px the
/// volume keeps its icon alone, under 498 px the small cover goes and the
/// slider is back, and under 440 px the card is Tinted's compact one.
#[test]
fn the_small_cover_gives_way_before_the_controls_do() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    let at = |width: f32| {
        let body = card_body(CardRoom::Cover(square(width)), CoverCardSurface::Frosted);
        (body.tile.is_some(), body.slider.is_some())
    };
    let steps = [598.0, 597.0, 498.0, 497.0, 440.0, 439.0].map(at);
    let compact = card_size(square(439.0), CoverCardSurface::Frosted);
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
    assert_eq!(compact, card_size(square(439.0), TINTED));
}

/// At every width each side of the transport has room for what it holds,
/// so nothing runs into the transport or the small cover; on Frosted each
/// side also stays clear of the transport, which at the last width of a
/// step read as one row of buttons with repeat in it.
#[test]
fn the_transport_row_always_fits_the_rows() {
    for width in 260..1200 {
        for height in [160.0, 200.0, 712.0] {
            for surface in [CoverCardSurface::Tinted, CoverCardSurface::Frosted] {
                let cover = Size::new(width as f32, height);
                let body = card_body(CardRoom::Cover(cover), surface);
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
                let least = if surface == CoverCardSurface::Frosted {
                    12.0
                } else {
                    0.0
                };
                assert!(
                    clear >= least,
                    "{surface} on {cover:?}: {clear} clear of {body:?}"
                );
            }
        }
    }
}

/// In a pane of its own the card fills it, and grows with it while every
/// control (and Frosted's small cover) keeps its room; a pane smaller
/// than the full card takes the steps a cover's width takes.
#[test]
fn a_card_in_a_pane_fills_it_and_grows_with_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = RoundedModeGuard::set(RoundedMode::On);
    for surface in [CoverCardSurface::Tinted, CoverCardSurface::Frosted] {
        for width in (PANE_MIN_CARD.width as u32..1900).step_by(7) {
            for height in [
                PANE_MIN_CARD.height,
                158.0,
                172.0,
                300.0,
                420.0,
                600.0,
                900.0,
                1400.0,
            ] {
                let pane = Size::new(width as f32, height);
                let (room, scale) = in_pane(pane, surface);
                assert!((1.0..=2.0).contains(&scale));
                let own = room.size();
                let inside = inside_margin(pane);
                assert!((own.width * scale - inside.width).abs() < 0.01);
                assert!((own.height * scale - inside.height).abs() < 0.01);
                let body = card_body(room, surface);
                assert_eq!(body.width, own.width, "{surface} in {pane:?}");
                let group = body.group_height();
                assert!(
                    group + 2.0 * body.padding <= own.height + 0.01,
                    "{surface} in {pane:?}: {body:?}"
                );
                if scale > 1.0 {
                    assert!(body.slider.is_some(), "{surface} in {pane:?}");
                    assert_eq!(
                        body.tile.is_some(),
                        surface == CoverCardSurface::Frosted,
                        "{pane:?}"
                    );
                }
            }
        }
    }
    // The narrowest pane with every control, on each surface: a hair
    // narrower and one goes (or, on Frosted, the cover moves above).
    let frosted = card_body(
        CardRoom::pane(Size::new(PANE_FROSTED_FULL_WIDTH, 172.0)),
        CoverCardSurface::Frosted,
    );
    let narrower = card_body(
        CardRoom::pane(Size::new(PANE_FROSTED_FULL_WIDTH - 1.0, 172.0)),
        CoverCardSurface::Frosted,
    );
    assert_eq!(
        (frosted.tile, frosted.slider),
        (Some(Tile::beside(140.0)), Some(FROSTED_VOLUME_LENGTH))
    );
    assert_eq!(narrower.slider, None);
    assert_eq!(
        PANE_MIN_CARD.height,
        Metrics::compact().height(TIGHT_PADDING) + 2.0 * PANE_MARGIN
    );
    assert_eq!(
        PANE_MIN_CARD.width,
        card_size(square(260.0), TINTED).width + 2.0 * PANE_MARGIN,
        "the card on the narrowest cover, and the margin"
    );
}

/// The narrowest card pane with every control on Tinted and Theme is just
/// over the card on a [`COMPACT_COVER_WIDTH`] cover, so it takes that
/// cover's steps, not the compact ones under it.
#[test]
fn the_full_pane_card_is_just_over_the_card_on_the_compact_step() {
    let on_cover = card_size(Size::new(COMPACT_COVER_WIDTH, 712.0), TINTED).width;
    assert!(
        on_cover < PANE_FULL_WIDTH && PANE_FULL_WIDTH - on_cover < 2.0,
        "{on_cover}"
    );
    let full = CardRoom::pane(Size::new(PANE_FULL_WIDTH, Metrics::FULL.height(PADDING)));
    assert!(!full.compact());
    assert!(card_body(full, TINTED).slider.is_some());
}

/// A card pane leaves the slot list's row inset around the card on every
/// side (the owner: a card hugging the window's edges over
/// the Queue "looks funny" beside its inset rows), in either corner mode,
/// and the rows it reports for the toasts sit inside that margin.
#[test]
fn a_card_pane_leaves_the_rows_inset_around_the_card() {
    assert_eq!(PANE_MARGIN, widgets::slot_list::SLOT_CARD_INSET);
    for surface in [TINTED, CoverCardSurface::Frosted, CoverCardSurface::Theme] {
        for pane in [
            Size::new(587.0, 158.0),
            Size::new(1587.0, 300.0),
            Size::new(346.0, 668.0),
        ] {
            let (room, scale) = in_pane(pane, surface);
            let drawn = room.size() * scale;
            assert!(
                (pane.width - drawn.width - 2.0 * PANE_MARGIN).abs() < 0.01,
                "{surface} {pane:?}"
            );
            assert!(
                (pane.height - drawn.height - 2.0 * PANE_MARGIN).abs() < 0.01,
                "{surface} {pane:?}"
            );
            let (top, height) = rows_in_pane(pane, surface);
            assert!(
                top >= PANE_MARGIN && top + height <= pane.height - PANE_MARGIN,
                "{surface} {pane:?}"
            );
        }
    }
}

/// A tall pane stacks the Frosted card: the cover above the rows, as wide
/// as they are while the pane's height allows, the two centred together.
/// A wide pane keeps it beside them, and a pane with room for neither has
/// no small cover.
#[test]
fn a_tall_pane_puts_the_small_cover_above_the_rows() {
    let body = |width, height| {
        let (room, _) = in_pane(Size::new(width, height), CoverCardSurface::Frosted);
        card_body(room, CoverCardSurface::Frosted)
    };
    // The owner's window split in four: the tall pane was an empty strip
    // of frost with the rows in its middle.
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
        (PANE_FROSTED_FULL_WIDTH + 2.0 * PANE_MARGIN, 500.0),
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
    // The other surfaces have no small cover, in any pane.
    let (room, _) = in_pane(Size::new(346.0, 668.0), TINTED);
    assert_eq!(card_body(room, TINTED).tile, None);
}

/// Over a cover the card never stacks, however tall that is.
#[test]
fn the_card_over_a_cover_never_stacks() {
    for width in (260..1200).step_by(9) {
        for height in [160.0, 400.0, 712.0, 1400.0] {
            let cover = Size::new(width as f32, height);
            let body = card_body(CardRoom::Cover(cover), CoverCardSurface::Frosted);
            assert!(body.tile.is_none_or(|tile| !tile.above), "{cover:?}");
        }
    }
}

/// Frosted sits everywhere Tinted sits: a cover has room for the card or
/// not, whatever the surface.
#[test]
fn every_surface_fits_the_same_covers() {
    for width in [260.0, 380.0, 420.0, 471.0, 572.0, 712.0, 1587.0] {
        for height in 100..400 {
            let cover = Size::new(width, height as f32);
            for surface in [
                CoverCardSurface::Tinted,
                CoverCardSurface::Frosted,
                CoverCardSurface::Theme,
            ] {
                assert_eq!(
                    card_fits(cover),
                    cover.height >= card_size(cover, surface).height + 2.0 * CARD_MIN_GUTTER,
                    "{surface} on {cover:?}"
                );
            }
        }
    }
    // A strip of a cover: the compact rows, the small cover as tall.
    let strip = card_body(
        CardRoom::Cover(Size::new(1587.0, 160.0)),
        CoverCardSurface::Frosted,
    );
    assert_eq!(strip.tile, Some(Tile::beside(108.0)));
    assert_eq!(strip.m, Metrics::compact());
}

/// The slide moves the resting card by its height and gutter, down from
/// the bottom edge or up past the top one; the middle card drops out of
/// its slot, its shadow with it.
#[test]
fn the_slide_takes_the_card_out_past_its_edge() {
    let cover = Rectangle::new(Point::new(0.0, 0.0), square(712.0));
    let rest = card_rect(cover, CoverCardPosition::Bottom, TINTED);
    let gone = card_slid_rect(cover, CoverCardPosition::Bottom, TINTED, 1.0);
    assert!((gone.y - (cover.y + cover.height)).abs() < 0.01);
    assert_eq!(gone.size(), rest.size());
    // Top goes until its shadow, which falls down into the cover, has
    // left it too: stopped on the edge, it left the shadow drawn along
    // the cover's top (iced draws a container whose bounds overlap its
    // clip by any amount, and f32 sums leave a few 1e-5 px on some
    // sizes, such as this 559 px square).
    let gone = card_slid_rect(cover, CoverCardPosition::Top, TINTED, 1.0);
    assert!((gone.y + gone.height + card_halo() - cover.y).abs() < 0.01);
    let odd = Rectangle::new(Point::new(0.0, 240.0), square(559.0));
    let gone = card_slid_rect(odd, CoverCardPosition::Top, TINTED, 1.0);
    assert!(gone.intersection(&odd).is_none(), "{gone:?} on {odd:?}");

    let slot = card_clip(cover, CoverCardPosition::Middle, TINTED);
    let gone = card_slid_rect(cover, CoverCardPosition::Middle, TINTED, 1.0);
    assert!(
        (gone.y - card_halo() - (slot.y + slot.height)).abs() < 0.01,
        "the card's shadow has left its slot: {gone:?} {slot:?}"
    );
    let half = card_slid_rect(cover, CoverCardPosition::Middle, TINTED, 0.5);
    let rest = card_rect(cover, CoverCardPosition::Middle, TINTED);
    assert!(half.y > rest.y && half.y < slot.y + slot.height);
}

/// Top and Bottom sit their gutter in from their edge; Middle centred on
/// the cover's height. All three keep the width and the centring.
#[test]
fn the_three_positions_place_the_card_on_the_cover() {
    let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(900.0, 900.0));
    let card = card_rect(cover, CoverCardPosition::Bottom, TINTED);
    assert_eq!(card.width, CARD_MAX_WIDTH);
    assert!((card.center_x() - cover.center_x()).abs() < 0.01);
    assert!((cover.y + cover.height - (card.y + card.height) - 40.0).abs() < 0.01);
    let top = card_rect(cover, CoverCardPosition::Top, TINTED);
    assert!((top.y - (cover.y + 40.0)).abs() < 0.01);
    let middle = card_rect(cover, CoverCardPosition::Middle, TINTED);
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
        assert_eq!(card_clip(cover, position, TINTED), cover);
    }
    let rest = card_rect(cover, CoverCardPosition::Middle, TINTED);
    let slot = card_clip(cover, CoverCardPosition::Middle, TINTED);
    let halo = card_halo();
    assert!(halo > 0.0);
    assert!((slot.y - (rest.y - halo)).abs() < 0.01);
    assert!((slot.height - (rest.height + 2.0 * halo)).abs() < 0.01);
    assert!((slot.x - (rest.x - halo)).abs() < 0.01);
    // A short cover cuts the slot to itself.
    let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
    let slot = card_clip(strip, CoverCardPosition::Middle, TINTED);
    assert!(slot.y >= strip.y && slot.y + slot.height <= strip.y + strip.height + 0.01);
    let rest = card_rect(strip, CoverCardPosition::Middle, TINTED);
    assert!((rest.center_y() - strip.center_y()).abs() < 0.01);
    assert!(rest.y >= strip.y && rest.y + rest.height <= strip.y + strip.height);
}

#[test]
fn a_narrow_cover_keeps_a_margin_each_side() {
    let cover = Rectangle::new(Point::ORIGIN, Size::new(420.0, 420.0));
    let card = card_rect(cover, CoverCardPosition::Bottom, TINTED);
    assert!((card.width - (420.0 - 2.0 * card_margin(420.0))).abs() < 0.01);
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
        mouse, window,
    };

    use super::{super::*, TINTED};
    use crate::widgets::{
        player_bar::mode_descriptor_tests::sample_data, pointer_gate::PointerGate,
    };

    async fn software_renderer() -> iced::Renderer {
        <iced::Renderer as Headless>::new(Settings::default(), Some("tiny-skia"))
            .await
            .expect("the software renderer needs no GPU")
    }

    /// A song playing 20 s into 3:20, with a queue behind it.
    fn playing_bar() -> PlayerBarViewData {
        let mut bar = sample_data();
        bar.track_title = "A Song".to_owned();
        bar.track_artist = "An Artist".to_owned();
        bar.has_queue = true;
        bar.playback_duration = 200;
        bar.playback_position = 20;
        bar
    }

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
        let ground = CardGround::Theme;
        card_on(
            renderer, bar, starred, ground, TINTED, cover, live, events, at,
        )
    }

    /// [`card_events`] on `ground`, at `surface`'s size.
    #[expect(
        clippy::too_many_arguments,
        reason = "what is drawn and what is done to it, for one test each"
    )]
    fn card_on(
        renderer: &iced::Renderer,
        bar: &PlayerBarViewData,
        starred: Option<bool>,
        ground: CardGround,
        surface: CoverCardSurface,
        cover: Size,
        live: bool,
        events: &[Event],
        at: Point,
    ) -> Vec<PlayerBarMessage> {
        let size = card_size(cover, surface);
        let mut card = PointerGate::new(
            cover_card(CoverCardData {
                bar,
                starred,
                song_menu: (false, None),
                has_local_path: false,
                ground,
                room: CardRoom::Cover(cover),
                surface,
                at_top: false,
            }),
            live,
        );
        let mut tree = Tree::new(&card);
        tree.diff(&mut card);
        card.layout(&mut tree, renderer, &layout::Limits::new(Size::ZERO, size));
        static HEADLESS: window::Headless = window::Headless;
        let mut bus = Bus::new();
        let laid_out = Layout::new(tree.size);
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
        }
        bus.drain().map(|(message, _)| message).collect()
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
        let size = card_size(cover, TINTED);
        let Body { m, padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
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
                    size.width - padding - VOLUME_LENGTH / 2.0,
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
        let small = card_size(compact, TINTED);
        let Body { m, padding, .. } = card_body(CardRoom::Cover(compact), TINTED);
        let icon = Point::new(
            small.width - padding - SMALL_BUTTON / 2.0,
            small.height - padding - m.transport_row / 2.0,
        );
        assert_eq!(
            volume_steps(&wheel_at(&renderer, compact, true, icon)),
            vec![step]
        );
    }

    /// On Frosted the small cover is part of the card: the wheel on it
    /// sets the volume, and so it does with no picture landed yet.
    #[tokio::test]
    async fn the_wheel_on_the_small_cover_sets_the_volume() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let size = card_size(cover, CoverCardSurface::Frosted);
        let step =
            crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 });
        let picture = || CardPictures {
            ground: image::Handle::from_rgba(1, 1, vec![90, 20, 20, 255]),
            tile: image::Handle::from_rgba(1, 1, vec![200, 40, 40, 255]),
        };
        for over in [None, Some(picture())] {
            let sent = card_on(
                &renderer,
                &playing_bar(),
                Some(false),
                CardGround::Frosted(Box::new(FrostedCover {
                    under: None,
                    over,
                    shown: 1.0,
                    station: false,
                })),
                CoverCardSurface::Frosted,
                cover,
                true,
                &[Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                })],
                Point::new(size.width - PADDING - 70.0, size.height / 2.0),
            );
            assert_eq!(volume_steps(&sent), vec![step]);
        }
    }

    /// A drag of the volume outlives a pane that stacks the card under it
    /// and another surface picked: the rows keep their place in the tree,
    /// so the release still commits the volume.
    #[tokio::test]
    async fn a_volume_drag_outlives_a_step_of_the_card() {
        let renderer = software_renderer().await;
        let bar = playing_bar();
        let card = |pane: Size, surface| {
            let (room, _) = in_pane(pane, surface);
            let card = cover_card(CoverCardData {
                bar: &bar,
                starred: Some(false),
                song_menu: (false, None),
                has_local_path: false,
                ground: CardGround::Theme,
                room,
                surface,
                at_top: false,
            });
            (card, room)
        };
        let frosted = CoverCardSurface::Frosted;
        let wide = Size::new(600.0, 172.0 + 2.0 * PANE_MARGIN);
        for (pane, surface) in [(Size::new(420.0, 420.0), frosted), (wide, TINTED)] {
            let (mut before, room) = card(wide, frosted);
            let mut tree = Tree::new(&before);
            tree.diff(&mut before);
            let size = room.size();
            let limits = layout::Limits::new(Size::ZERO, size);
            before.layout(&mut tree, &renderer, &limits);
            let Body { m, padding, .. } = card_body(room, frosted);
            let on_slider = Point::new(
                size.width - padding - m.rows_height() - TILE_GAP - FROSTED_VOLUME_LENGTH / 2.0,
                size.height - padding - m.transport_row / 2.0,
            );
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
            let (mut after, room) = card(pane, surface);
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
            let sent: Vec<_> = bus.drain().map(|(message, _)| message).collect();
            assert!(
                matches!(sent.last(), Some(PlayerBarMessage::VolumeCommitted(_))),
                "to {pane:?} on {surface}: {sent:?}"
            );
        }
    }

    /// The heart's centre on the full card over `cover`: left of the ⋯,
    /// at the song row's middle.
    fn heart_spot(cover: Size) -> Point {
        let size = card_size(cover, TINTED);
        let Body { m, padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
        let right = size.width - Body::rows_inset(padding);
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

    /// A hidden card is inert (its layer's `PointerGate`): the wheel over
    /// where it sits reaches the cover, not the volume.
    #[tokio::test]
    async fn the_wheel_over_a_hidden_card_sets_nothing() {
        let renderer = software_renderer().await;
        let cover = Size::new(712.0, 712.0);
        let Body { padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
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
        let cover = FrostedCover {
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
    assert_eq!(Ink::on(TINTED).small, theme::fg2());
    assert_eq!(Ink::on(CoverCardSurface::Theme).dimmed, theme::fg4());
    let frosted = Ink::on(CoverCardSurface::Frosted);
    assert_eq!(frosted.small, cover_frost::small_ink(theme::fg0()));
    assert_eq!(frosted.main, theme::fg0());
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
    let ink = Ink::on(TINTED);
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
    // + 2 x 8: a third of a 372 px cover, not two fifths.
    assert_eq!(card_size(square(372.0), TINTED).height, 132.0);
    assert_eq!(card_size(square(712.0), TINTED).height, 158.0);
}
