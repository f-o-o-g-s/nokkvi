//! What the card is drawn on and in: its ground (Tinted, Frosted, Theme),
//! its ink, rim and shadows, the ground's layers, and the small cover every
//! surface draws.

use super::*;

/// What the card is drawn on. A cover's ground fades in over the Theme
/// ground when it arrives (Tinted's by `shown`, 0..=1).
#[derive(Debug, Clone, Copy)]
pub(crate) enum CardGround {
    /// One colour from the cover.
    Tinted { color: Color, shown: f32 },
    /// The cover itself, blurred ([`CardCover`]'s grounds).
    Frosted,
    /// The theme's raised surface.
    Theme,
}

impl CardGround {
    /// The one colour the card's inks are judged on: the cover's, from the
    /// start of its fade, or the theme's surface, which is under a frost too.
    fn colour(self) -> Color {
        match self {
            Self::Tinted { color, .. } => color,
            Self::Theme | Self::Frosted => theme::bg1(),
        }
    }
}

/// The playing cover as the card draws it: small and sharp beside the rows
/// (above them in a stacked pane) on every surface, and blurred as Frosted's
/// ground.
#[derive(Debug, Clone)]
pub(crate) struct CardCover {
    /// The cover before it, while `over` fades in on top.
    pub under: Option<CardPictures>,
    /// `None` while the cover is on its way, or where there is none: a glyph
    /// in the small cover's place, and the Theme ground on Frosted.
    pub over: Option<CardPictures>,
    /// How far `over` has faded in, 0..=1.
    pub shown: f32,
    /// A station plays: its glyph stands in for a missing picture.
    pub station: bool,
}

impl CardCover {
    /// How much of `under` is drawn: all of it under a cover fading in (two
    /// half-drawn pictures would let what is behind them through), and fading
    /// out where no cover follows it.
    pub(super) fn under_shown(&self) -> f32 {
        if self.over.is_some() {
            1.0
        } else {
            1.0 - self.shown
        }
    }

    /// The two pictures drawn and how much of each: the cover before, then
    /// the one fading in over it. Frosted's ground and the small cover both
    /// draw these, so the two fade as one.
    fn layers(&self) -> [(Option<&CardPictures>, f32); 2] {
        [
            (self.under.as_ref(), self.under_shown()),
            (self.over.as_ref(), self.shown),
        ]
    }

    /// How much of the glyph standing in for a picture is drawn.
    pub(super) fn glyph_shown(&self) -> f32 {
        match (&self.under, &self.over) {
            (Some(_), Some(_)) => 0.0,
            (None, Some(_)) => 1.0 - self.shown,
            (Some(_), None) => self.shown,
            (None, None) => 1.0,
        }
    }
}

/// The share of the text's colour an unfilled track takes on the frost. Kept
/// low for the filled part's sake: the ground may be as bright as the small
/// text allows, where a 30 % track came within 1.02:1 of the accent (Tomorrow's
/// Harvest under Svalbard) and the playhead was lost; at 20 % it is 1.25:1
/// there and 1.5 to 3:1 on most covers, and the track still shows.
const FROSTED_TRACK: f32 = 0.20;
/// ... and under dark text, where the played part takes the text's colour and
/// not the accent ([`Ink::played`]): the track can be plainer beside that.
const FROSTED_TRACK_LIGHT: f32 = 0.30;

/// The seek bar's unplayed part on Tinted and Theme, as a share of the text's
/// colour: the usual one and the other to fall back on ([`plain_track`]).
const TRACKS_ON_DARK: [f32; 2] = [0.38, 0.20];
const TRACKS_ON_LIGHT: [f32; 2] = [0.20, 0.32];
/// The contrast under which the played part is lost on the usual track.
const TRACK_APART: f32 = 1.5;

/// What `ink` comes out as on `ground`, by its alpha.
pub(super) fn drawn_on(ground: Color, ink: Color) -> Color {
    let mix = |g: f32, i: f32| g + (i - g) * ink.a;
    Color::from_rgb(
        mix(ground.r, ink.r),
        mix(ground.g, ink.g),
        mix(ground.b, ink.b),
    )
}

/// The unplayed track on a plain card: the usual share of `main`, the text's
/// colour, unless `played` (the accent) is lost on it, then the share further
/// from the accent. By the contrast alone: a hue of its own does not make up
/// for it (Dracula's accent on its own card had 1.07:1 at the usual share, a
/// line with no playhead). It has to show on each of `grounds`: a Tinted card
/// is on the theme's surface between two covers, and by the tint alone the
/// track of six themes changed tone at every song.
pub(super) fn plain_track(played: Color, main: Color, grounds: [Color; 2]) -> f32 {
    let apart = |a: f32| {
        let [one, other] = grounds.map(|ground| {
            let track = drawn_on(ground, Color { a, ..main });
            theme::contrast_ratio(played, track)
        });
        one.min(other)
    };
    // By the text, never by the mode: a theme without light colours keeps its
    // dark card in light mode.
    let [usual, other] = if cover_frost::ink_is_light(main) {
        TRACKS_ON_DARK
    } else {
        TRACKS_ON_LIGHT
    };
    if apart(usual) >= TRACK_APART.min(apart(other)) {
        usual
    } else {
        other
    }
}

/// The colours the card's text, icons and tracks are drawn in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ink {
    /// The title, previous and next.
    pub(super) main: Color,
    /// The subtitle, the times and the small icons.
    pub(super) small: Color,
    /// Previous and next with nothing to skip through.
    pub(super) dimmed: Color,
    /// The seek bar's played part, the volume's filled one and their handles:
    /// `None` for the accent.
    pub(super) played: Option<Color>,
    /// The seek bar's unplayed part.
    pub(super) unplayed: Color,
    /// The volume slider's unfilled track.
    pub(super) rail: Color,
    /// A station's inert seek line.
    pub(super) line: Color,
}

impl Ink {
    /// The theme's own tiers on Tinted and Theme, the track by what is under
    /// it. On Frosted they are too dim
    /// for a picture (the ground would have to go near black under them), so
    /// everything takes the theme's main text colour, at a share of it. The
    /// tracks take that colour everywhere, so they pick up the ground's hue
    /// (a fixed grey read dirty on a coloured card).
    pub(super) fn on(surface: CoverCardSurface, ground: CardGround) -> Self {
        let main = theme::fg0();
        let at = |a: f32| Color { a, ..main };
        match surface {
            CoverCardSurface::Tinted | CoverCardSurface::Theme => {
                // By the text, never by the mode: a theme without light
                // colours keeps its dark card in light mode.
                let on_dark = cover_frost::ink_is_light(main);
                let by_ground = |dark: f32, light: f32| at(if on_dark { dark } else { light });
                Self {
                    main,
                    small: theme::fg2(),
                    dimmed: theme::fg4(),
                    played: None,
                    unplayed: at(plain_track(
                        theme::accent_fill(),
                        main,
                        [theme::bg1(), ground.colour()],
                    )),
                    rail: by_ground(0.18, 0.14),
                    line: at(0.20),
                }
            }
            CoverCardSurface::Frosted => Self::on_frost(main),
        }
    }

    /// On Frosted, by the theme's text colour. Its ground is as light as dark
    /// text can stand, or as dark as light text can: every accent reads on the
    /// second and hardly any on the first (1.0 to 1.14:1 measured on two
    /// covers, a seek bar with no playhead), so there the played part takes the
    /// ink the ground was made for.
    pub(super) fn on_frost(main: Color) -> Self {
        let at = |a: f32| Color { a, ..main };
        let small = cover_frost::small_ink(main);
        let (played, track) = if cover_frost::ink_is_light(main) {
            (None, FROSTED_TRACK)
        } else {
            (Some(small), FROSTED_TRACK_LIGHT)
        };
        Self {
            main,
            small,
            dimmed: at(0.40),
            played,
            unplayed: at(track),
            rail: at(track),
            line: at(track),
        }
    }
}

impl Ink {
    /// The same with the small text as strong as it gets on `ground`, for the
    /// visualizer behind it ([`CardVisualizer`]): on a dim tier the bars
    /// would have to go nearly out of sight.
    pub(super) fn over_bars(self, ground: CardGround) -> Self {
        match ground {
            CardGround::Tinted { .. } | CardGround::Theme => Self {
                small: small_over_bars(self.small, self.main, ground.colour()),
                ..self
            },
            // `small` is the frost's own ink already.
            CardGround::Frosted => self,
        }
    }
}

/// The small text's ink with the visualizer behind it: the card's `own`, or
/// a step back from the title's `main` where that reads better on `ground`.
/// Most themes' `own` is the stronger one; Svalbard's is a dim tier.
pub(super) fn small_over_bars(own: Color, main: Color, ground: Color) -> Color {
    let raised = cover_frost::small_ink(main);
    let reads = |ink| cover_frost::small_text_contrast(ground, ink);
    if reads(raised) > reads(own) {
        raised
    } else {
        own
    }
}

/// Whether the card and its small cover are round. The card is a container,
/// so by default it rounds with the app's own (not under Player Only, which
/// rounds the controls on it: the `_player` radii in `rows.rs`).
fn is_round(corners: CoverCardCorners) -> bool {
    match corners {
        CoverCardCorners::MatchApp => theme::is_rounded_mode(),
        CoverCardCorners::Square => false,
        CoverCardCorners::Round => true,
    }
}

/// The card's corners.
pub(super) fn card_radius(corners: CoverCardCorners) -> iced::border::Radius {
    theme::ui_radius_lg_if(is_round(corners))
}

/// The small cover's corners, a step under the card's.
pub(super) fn tile_radius(corners: CoverCardCorners) -> iced::border::Radius {
    theme::ui_radius_md_if(is_round(corners))
}

/// The 1 px rim around the card and its small cover, lighter at the top for
/// nokkvi's bevel (iced has no per-side border colour, so the top highlight
/// is a line of its own, inset by the corner radius).
#[derive(Debug, Clone, Copy)]
pub(super) struct Rim {
    edge: Color,
    top: Color,
}

impl Rim {
    /// The card's own on `surface`; Frosted is a picture.
    pub(super) fn on(surface: CoverCardSurface) -> Self {
        match surface {
            CoverCardSurface::Tinted | CoverCardSurface::Theme => {
                Self::new(cover_frost::ink_is_light(theme::fg0()), 0.10, 0.16)
            }
            CoverCardSurface::Frosted => Self::on_picture(),
        }
    }

    /// Around a picture, Frosted's ground or the small cover on any surface:
    /// glass over it, so it is stronger, and it follows the text's lightness,
    /// as Frosted's ground does.
    pub(super) fn on_picture() -> Self {
        Self::new(cover_frost::ink_is_light(theme::fg0()), 0.16, 0.34)
    }

    /// White at `edge` and `top` on a dark ground, else a dark edge under a
    /// white highlight.
    fn new(dark_ground: bool, edge: f32, top: f32) -> Self {
        if dark_ground {
            Self {
                edge: faded(Color::WHITE, edge),
                top: faded(Color::WHITE, top),
            }
        } else {
            Self {
                edge: faded(Color::BLACK, 0.10),
                top: faded(Color::WHITE, 0.55),
            }
        }
    }
}

pub(super) fn card_shadow() -> Shadow {
    Shadow {
        color: Color {
            a: if theme::is_light_mode() { 0.22 } else { 0.45 },
            ..Color::BLACK
        },
        offset: Vector::new(0.0, 6.0),
        blur_radius: 24.0,
    }
}

fn tile_shadow() -> Shadow {
    Shadow {
        color: faded(
            Color::BLACK,
            if theme::is_light_mode() { 0.25 } else { 0.50 },
        ),
        offset: Vector::new(0.0, 4.0),
        blur_radius: 14.0,
    }
}

/// A solid layer the card's size: the shadow (iced draws one only under a
/// solid background), and the whole ground for Tinted and Theme.
fn solid_layer<'a>(
    size: Size,
    radius: iced::border::Radius,
    fill: Color,
    shadow: bool,
) -> Element<'a, PlayerBarMessage> {
    container(Space::new())
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .style(move |_: &Theme| container::Style {
            background: Some(fill.into()),
            border: Border {
                radius,
                ..Default::default()
            },
            shadow: if shadow {
                card_shadow()
            } else {
                Shadow::default()
            },
            ..Default::default()
        })
        .boxed()
}

/// How much of its length the highlight takes to fade in, and out.
const HIGHLIGHT_FADE: f32 = 0.22;

/// The rim of something `size` big with `corners`, and the highlight along
/// its top edge.
fn rim_layer<'a>(
    size: Size,
    corners: iced::border::Radius,
    rim: Rim,
    fades: bool,
) -> Element<'a, PlayerBarMessage> {
    let inset = corners.top_left.max(4.0);
    let top = if fades {
        let out = faded(rim.top, 0.0);
        iced::gradient::Linear::new(iced::Degrees(90.0))
            .add_stop(0.0, out)
            .add_stop(HIGHLIGHT_FADE, rim.top)
            .add_stop(1.0 - HIGHLIGHT_FADE, rim.top)
            .add_stop(1.0, out)
            .into()
    } else {
        iced::Background::Color(rim.top)
    };
    let highlight = container(Space::new())
        .width(Length::Fixed((size.width - 2.0 * inset).max(0.0)))
        .height(Length::Fixed(1.0))
        .style(move |_: &Theme| container::Style {
            background: Some(top),
            ..Default::default()
        });
    container(container(highlight).padding([0.0, inset]))
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .style(move |_: &Theme| container::Style {
            border: Border {
                color: rim.edge,
                width: 1.0,
                radius: corners,
            },
            ..Default::default()
        })
        .boxed()
}

/// A picture stretched over `size` with `corners`, `shown` of the way in; a
/// placeholder where there is none, so the layers over it keep their place.
fn picture_layer<'a>(
    picture: Option<image::Handle>,
    size: Size,
    corners: iced::border::Radius,
    shown: f32,
) -> Element<'a, PlayerBarMessage> {
    match picture {
        Some(handle) => image(handle)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
            .content_fit(iced::ContentFit::Fill)
            .border_radius(corners)
            .opacity(shown)
            .boxed(),
        None => Space::new().boxed(),
    }
}

pub(super) fn faded(color: Color, shown: f32) -> Color {
    Color {
        a: color.a * shown,
        ..color
    }
}

/// The card's layers under its content, always [`GROUND_LAYERS`] of them
/// (a `Stack` matches its children's state by position, so the content on
/// top keeps its marquee and a drag of its slider as the ground changes):
/// the Theme ground with the shadow, then the cover's colour faded in by
/// `shown`, or `cover` frosted over the one before it (or placeholders),
/// then the rim.
pub(super) fn ground_layers<'a>(
    ground: CardGround,
    cover: &CardCover,
    size: Size,
    rim: Rim,
    corners: CoverCardCorners,
) -> [Element<'a, PlayerBarMessage>; GROUND_LAYERS] {
    let radius = card_radius(corners);
    let (under, over) = match ground {
        CardGround::Tinted { color, shown } => (
            solid_layer(size, radius, faded(color, shown), false),
            Space::new().boxed(),
        ),
        CardGround::Frosted => {
            let [under, over] = cover.layers().map(|(pictures, shown)| {
                picture_layer(pictures.map(|p| p.ground.clone()), size, radius, shown)
            });
            (under, over)
        }
        CardGround::Theme => (Space::new().boxed(), Space::new().boxed()),
    };
    [
        solid_layer(size, radius, theme::bg1(), true),
        under,
        over,
        rim_layer(size, radius, rim, false),
    ]
}

/// How many layers [`ground_layers`] returns.
pub(super) const GROUND_LAYERS: usize = 4;

/// The sharp cover beside the rows, `side` px square: its shadow and the
/// glyph that stands in for a missing picture, the pictures as the ground
/// fades them, and the rim. Each is a layer of its own: iced draws a layer's
/// boxes before its pictures, so a rim on the picture's own layer would hide
/// under it. The same on every surface. `drawn_over` is what is drawn on the cover
/// (the visualizer, or a placeholder that keeps its layer).
pub(super) fn small_cover<'a>(
    side: f32,
    cover: &CardCover,
    corners: CoverCardCorners,
    drawn_over: Element<'a, PlayerBarMessage>,
) -> Element<'a, PlayerBarMessage> {
    let size = Size::new(side, side);
    let radius = tile_radius(corners);
    let glyph = if cover.station {
        "assets/icons/radio-tower.svg"
    } else {
        "assets/icons/disc-3.svg"
    };
    let glyph_color = faded(theme::fg4(), cover.glyph_shown());
    let base = container(svg_icon(glyph, side * TILE_GLYPH, glyph_color))
        .center_x(Length::Fixed(side))
        .center_y(Length::Fixed(side))
        .style(move |_: &Theme| container::Style {
            background: Some(theme::bg2().into()),
            border: Border {
                radius,
                ..Default::default()
            },
            shadow: tile_shadow(),
            ..Default::default()
        });
    let [under, over] = cover.layers().map(|(pictures, shown)| {
        picture_layer(pictures.map(|p| p.tile.clone()), size, radius, shown)
    });
    Stack::with_children([
        base.boxed(),
        under,
        over,
        drawn_over,
        rim_layer(size, radius, Rim::on_picture(), true),
    ])
    .width(Length::Fixed(side))
    .height(Length::Fixed(side))
    .boxed()
}

/// The missing picture's glyph, as a share of the small cover's side.
const TILE_GLYPH: f32 = 0.30;
