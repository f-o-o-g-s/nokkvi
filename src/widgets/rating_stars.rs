//! Five stars for one song, on the Now Playing card: a press on star N rates
//! the song N, or one less where its rating already ends on N
//! (`compute_rating_toggle`, what every list does); the pointer on star N
//! lights stars 1..=N.
//!
//! The hover lives in the widget's own tree state, so moving over the stars
//! sends no message ([`State`]):
//! - a preview starts only on a `CursorMoved` over a star (a card sliding
//!   under a still pointer previews nothing) and goes when the pointer leaves,
//!   on a press, or when the song changes;
//! - after a press the stars show that press's result until the song's new
//!   rating arrives (the optimistic update is a later message), so the old
//!   rating never flashes in between, and then the rating; no preview comes
//!   back until the pointer reaches another star or leaves (taking star 3
//!   off, a pixel's move on it lit three pale stars, as if undone);
//! - for [`SONG_CHANGE_GRACE`] after the song they show changes a press
//!   rates nothing, so a click aimed at the last song never rates the next
//!   one;
//! - a preview is drawn only while `draw`'s own cursor is over the stars (a
//!   hidden card's gate passes none);
//! - a left press or a touch acts, and is captured, at the press; the wheel
//!   and the right button pass through (the card's volume and menu).
//!
//! A preview is drawn in a lighter fill than a rating ([`PREVIEW_ALPHA`]), so
//! the pointer passing over the stars never reads as a saved rating; on the
//! star the rating already ends on, the preview is that rating, drawn whole.
//! A press's held result is drawn whole too: it is the rating on its way.
//!
//! The hit areas fill the gaps between the stars and the widget's height;
//! [`RatingStars::lead`] px before the first star and
//! [`RatingStars::clear`] px after the last take no press: a scrolling title
//! keeps its distance, and a slip off star 5 never reaches the heart beside
//! it (loving a song rates it 5).

use std::time::{Duration, Instant};

use iced::{
    Color, Length, Point, Radians, Rectangle, Size,
    advanced::{
        Shell,
        layout::{Layout, Limits},
        renderer,
        svg::{Handle, Renderer as _, Svg},
        widget::{Meta, Tree, Widget, tree},
    },
    event::Event,
    mouse, touch,
};
use nokkvi_data::utils::formatters::compute_rating_toggle;

/// How long after the song changes a press on the stars rates nothing.
pub(crate) const SONG_CHANGE_GRACE: Duration = Duration::from_millis(300);

/// A previewed star's fill, as a share of a rated star's: lighter, so a
/// preview never passes for a saved rating.
pub(crate) const PREVIEW_ALPHA: f32 = 0.55;

const FILLED_SVG: &str = "assets/icons/star-filled.svg";
const OUTLINE_SVG: &str = "assets/icons/star.svg";

/// Five stars: `glyph` px each, `gap` px apart, as tall as `height` (the
/// row they sit in), with `lead` px before the first and `clear` px after
/// the last that take no press.
pub(crate) struct RatingStars<M> {
    song: String,
    /// The song's stars (0 for none), `None` while its row is not loaded: the
    /// stars draw empty and take no press.
    rating: Option<u8>,
    glyph: f32,
    gap: f32,
    height: f32,
    lead: f32,
    clear: f32,
    /// A lit star's fill.
    fill: Color,
    /// Every star's outline: a lit one's edge, an empty one's whole glyph.
    ink: Color,
    on_rate: fn(String, u8) -> M,
    filled: Handle,
    outline: Handle,
}

impl<M> RatingStars<M> {
    pub(crate) fn new(
        song: impl Into<String>,
        rating: Option<u8>,
        on_rate: fn(String, u8) -> M,
    ) -> Self {
        let handle = |path| Handle::from_memory(crate::embedded_svg::get_svg(path).as_bytes());
        Self {
            song: song.into(),
            rating: rating.map(|stars| stars.min(5)),
            glyph: 16.0,
            gap: 2.0,
            height: 16.0,
            lead: 0.0,
            clear: 0.0,
            fill: Color::WHITE,
            ink: Color::WHITE,
            on_rate,
            filled: handle(FILLED_SVG),
            outline: handle(OUTLINE_SVG),
        }
    }

    /// Each star's size and the space between two.
    pub(crate) const fn glyph(mut self, glyph: f32, gap: f32) -> Self {
        self.glyph = glyph;
        self.gap = gap;
        self
    }

    /// The widget's height: the stars sit on its middle, and a press anywhere
    /// up or down it hits the star there.
    pub(crate) const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Space before the first star that takes no press.
    pub(crate) const fn lead(mut self, lead: f32) -> Self {
        self.lead = lead;
        self
    }

    /// Space after the last star that takes no press.
    pub(crate) const fn clear(mut self, clear: f32) -> Self {
        self.clear = clear;
        self
    }

    pub(crate) const fn colors(mut self, fill: Color, ink: Color) -> Self {
        self.fill = fill;
        self.ink = ink;
        self
    }

    /// The width of five stars and the gaps between them.
    pub(crate) fn span(glyph: f32, gap: f32) -> f32 {
        5.0 * glyph + 4.0 * gap
    }

    /// The star whose hit area holds `at`: each takes half of the gap on
    /// either side, the first and last their outer edges.
    fn star_at(&self, bounds: Rectangle, at: Point) -> Option<u8> {
        let x = at.x - bounds.x - self.lead;
        let span = Self::span(self.glyph, self.gap);
        let inside =
            (0.0..span).contains(&x) && (bounds.y..=bounds.y + bounds.height).contains(&at.y);
        (inside && self.rating.is_some()).then(|| {
            let pitch = self.glyph + self.gap;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=4 first"
            )]
            let index = ((x + self.gap / 2.0) / pitch).floor().clamp(0.0, 4.0) as u8;
            index + 1
        })
    }
}

/// A press, held until the pointer reaches another star or leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    /// The star pressed: moves on it preview nothing.
    star: u8,
    /// What the press set, shown until the rating moves off `from`; `None`
    /// once it has, when the rating in force shows (the press's, or a
    /// refusal's old one).
    shows: Option<u8>,
    /// The rating the press saw: any other value is the answer.
    from: Option<u8>,
}

/// The stars' hover, held in the tree, so a move sends no message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct State {
    song: Option<String>,
    /// When the song last changed: presses wait out [`SONG_CHANGE_GRACE`].
    changed: Option<Instant>,
    /// The star the pointer previews.
    hover: Option<u8>,
    held: Option<Held>,
}

impl State {
    /// Take in the song and rating the card now draws: a new song drops the
    /// preview and the held press and starts the grace; the rating a held
    /// press waits for shows in place of the press's result.
    fn follow(&mut self, song: &str, rating: Option<u8>, now: Instant) {
        if self.song.as_deref() != Some(song) {
            *self = Self {
                song: Some(song.to_owned()),
                changed: Some(now),
                hover: None,
                held: None,
            };
        } else if let Some(held) = self.held.as_mut()
            && held.from != rating
        {
            held.shows = None;
        }
    }

    /// The pointer moved, onto star `over` or off the stars. True where the
    /// stars look different now.
    fn moved(&mut self, over: Option<u8>) -> bool {
        let before = (self.hover, self.held);
        match over {
            None => {
                self.hover = None;
                self.held = None;
            }
            // On the pressed star the press (then its rating) keeps showing.
            Some(star) if self.held.is_some_and(|held| held.star == star) => {}
            Some(star) => {
                self.held = None;
                self.hover = Some(star);
            }
        }
        before != (self.hover, self.held)
    }

    /// A press on `star` with the song at `rating`: the stars it sets, or
    /// `None` inside the grace after a song change.
    fn pressed(&mut self, star: u8, rating: Option<u8>, now: Instant) -> Option<u8> {
        let current = rating?;
        let settled = self
            .changed
            .is_none_or(|changed| now.saturating_duration_since(changed) >= SONG_CHANGE_GRACE);
        self.hover = None;
        if !settled {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a toggle of two star counts is one of them or one less"
        )]
        let shows = compute_rating_toggle(usize::from(current), usize::from(star)) as u8;
        self.held = Some(Held {
            star,
            shows: Some(shows),
            from: rating,
        });
        Some(shows)
    }

    /// The stars lit: a held press's result until its rating lands, else the
    /// preview's, else the rating; the first two only while the pointer is
    /// over the stars.
    #[cfg(test)]
    fn lit(&self, rating: Option<u8>, over: bool) -> u8 {
        self.shown(rating, over).0
    }

    /// [`Self::lit`], and whether that is a preview (drawn lighter): not on
    /// the star the rating ends on, where the preview is the rating.
    fn shown(&self, rating: Option<u8>, over: bool) -> (u8, bool) {
        let rated = rating.unwrap_or(0);
        match (over, self.held, self.hover) {
            (
                true,
                Some(Held {
                    shows: Some(shows), ..
                }),
                _,
            ) => (shows, false),
            (true, None, Some(star)) => (star, rating != Some(star)),
            // Off the stars, with no preview, or on the pressed star once
            // its rating landed: the rating in force.
            (false, _, _) | (true, Some(Held { shows: None, .. }), _) | (true, None, None) => {
                (rated, false)
            }
        }
    }
}

impl<M> Meta for RatingStars<M> {}

impl<M> Widget<M, iced::Theme, iced::Renderer> for RatingStars<M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    /// New stars start with no grace: nothing drew stars before them, so no
    /// press can have been aimed at another song's.
    fn state(&self) -> tree::State {
        tree::State::new(State {
            song: Some(self.song.clone()),
            ..State::default()
        })
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.state
            .downcast_mut::<State>()
            .follow(&self.song, self.rating, Instant::now());
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fixed(self.lead + Self::span(self.glyph, self.gap) + self.clear),
            Length::Fixed(self.height),
        )
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &iced::Renderer, limits: &Limits) {
        tree.size = limits.resolve(
            Length::Fixed(self.lead + Self::span(self.glyph, self.gap) + self.clear),
            Length::Fixed(self.height),
            Size::ZERO,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let press_at = match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let over = cursor
                    .position_over(bounds)
                    .and_then(|at| self.star_at(bounds, at));
                if state.moved(over) {
                    shell.request_redraw();
                }
                None
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                if state.moved(None) {
                    shell.request_redraw();
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_over(bounds)
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                bounds.contains(*position).then_some(*position)
            }
            _ => None,
        };
        let Some(star) = press_at.and_then(|at| self.star_at(bounds, at)) else {
            return;
        };
        shell.capture_event();
        if state.pressed(star, self.rating, Instant::now()).is_some() {
            shell.publish((self.on_rate)(self.song.clone(), star));
        }
        shell.request_redraw();
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if cursor
            .position_over(bounds)
            .and_then(|at| self.star_at(bounds, at))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<State>();
        let (lit, preview) = state.shown(self.rating, cursor.is_over(bounds));
        let top = bounds.y + (bounds.height - self.glyph) / 2.0;
        // The svg renderer tints with the colour's RGB alone: a lighter fill
        // goes through the opacity.
        let svg = |handle: &Handle, color, opacity| Svg {
            handle: handle.clone(),
            color: Some(color),
            rotation: Radians(0.0),
            opacity,
        };
        let fill_opacity = if preview { PREVIEW_ALPHA } else { 1.0 };
        for star in 1..=5u8 {
            let glyph = Rectangle {
                x: bounds.x + self.lead + f32::from(star - 1) * (self.glyph + self.gap),
                y: top,
                width: self.glyph,
                height: self.glyph,
            };
            if star <= lit {
                renderer.draw_svg(svg(&self.filled, self.fill, fill_opacity), glyph, bounds);
            }
            renderer.draw_svg(svg(&self.outline, self.ink, 1.0), glyph, bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_on(song: &str, rating: Option<u8>, at: Instant) -> State {
        let mut state = State::default();
        state.follow(song, rating, at);
        state
    }

    fn settled(at: Instant) -> Instant {
        at + SONG_CHANGE_GRACE
    }

    #[test]
    fn the_pointer_on_a_star_lights_it_and_those_before_it() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        assert_eq!(state.lit(Some(3), true), 3);
        assert!(state.moved(Some(5)));
        assert_eq!(state.lit(Some(3), true), 5);
        assert!(state.moved(Some(1)));
        assert_eq!(state.lit(Some(3), true), 1);
        assert!(!state.moved(Some(1)), "the same star changes nothing");
    }

    #[test]
    fn the_preview_shows_only_while_the_pointer_is_over_the_stars() {
        let mut state = state_on("a", Some(3), Instant::now());
        state.moved(Some(5));
        assert_eq!(
            state.lit(Some(3), false),
            3,
            "a hidden card draws the rating"
        );
    }

    #[test]
    fn the_star_the_rating_ends_on_shows_the_rating() {
        let mut state = state_on("a", Some(4), Instant::now());
        state.moved(Some(4));
        assert_eq!(state.lit(Some(4), true), 4);
    }

    #[test]
    fn leaving_the_stars_ends_the_preview() {
        let mut state = state_on("a", Some(2), Instant::now());
        state.moved(Some(5));
        assert!(state.moved(None));
        assert_eq!(state.lit(Some(2), true), 2);
    }

    #[test]
    fn a_press_rates_the_star_or_one_less_where_the_rating_ends() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        assert_eq!(state.pressed(5, Some(3), settled(start)), Some(5));
        let mut state = state_on("a", Some(3), start);
        assert_eq!(state.pressed(3, Some(3), settled(start)), Some(2));
        let mut state = state_on("a", Some(1), start);
        assert_eq!(state.pressed(1, Some(1), settled(start)), Some(0));
    }

    #[test]
    fn a_press_holds_its_result_until_the_rating_arrives() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.moved(Some(5));
        state.pressed(5, Some(3), settled(start));
        // The optimistic update has not landed: the old rating is still in.
        state.follow("a", Some(3), settled(start));
        assert_eq!(state.lit(Some(3), true), 5, "no flash of the old rating");
        assert!(!state.moved(Some(5)), "a move on the pressed star");
        assert_eq!(state.lit(Some(3), true), 5);
        state.follow("a", Some(5), settled(start));
        assert_eq!(state.lit(Some(5), true), 5);
    }

    #[test]
    fn after_a_press_the_stars_rest_on_the_result_until_another_star() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.moved(Some(3));
        // Taking star 3 off: 3 -> 2, and the rating lands.
        assert_eq!(state.pressed(3, Some(3), settled(start)), Some(2));
        state.follow("a", Some(2), settled(start));
        assert!(
            !state.moved(Some(3)),
            "a pixel's move on the pressed star previews nothing"
        );
        assert_eq!(
            state.shown(Some(2), true),
            (2, false),
            "not three pale stars, as if the click were undone"
        );
        assert!(state.moved(Some(4)), "another star previews again");
        assert_eq!(state.shown(Some(2), true), (4, true));
        assert!(state.moved(Some(3)));
        assert_eq!(
            state.shown(Some(2), true),
            (3, true),
            "back on the pressed star after another, it previews"
        );
    }

    #[test]
    fn another_star_before_the_rating_lands_previews_it() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(5, Some(3), settled(start));
        assert!(state.moved(Some(2)));
        assert_eq!(state.shown(Some(3), true), (2, true));
    }

    #[test]
    fn a_refused_rating_shows_on_the_pressed_star() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(3, Some(3), settled(start));
        // The optimistic update, then the server's refusal puts 3 back.
        state.follow("a", Some(2), settled(start));
        state.follow("a", Some(3), settled(start));
        assert!(!state.moved(Some(3)));
        assert_eq!(
            state.shown(Some(3), true),
            (3, false),
            "the rating in force"
        );
    }

    #[test]
    fn a_second_press_on_the_same_star_toggles_from_the_new_rating() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(3, Some(3), settled(start));
        state.follow("a", Some(2), settled(start));
        assert_eq!(state.pressed(3, Some(2), settled(start)), Some(3));
        assert_eq!(state.shown(Some(2), true), (3, false));
    }

    #[test]
    fn leaving_the_stars_drops_a_held_press() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(5, Some(3), settled(start));
        state.moved(None);
        assert_eq!(state.lit(Some(3), true), 3);
    }

    #[test]
    fn a_press_just_after_the_song_changes_rates_nothing() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        let changed = settled(start);
        state.follow("b", Some(1), changed);
        assert_eq!(
            state.pressed(4, Some(1), changed + Duration::from_millis(299)),
            None
        );
        assert_eq!(
            state.pressed(4, Some(1), changed + SONG_CHANGE_GRACE),
            Some(4)
        );
    }

    #[test]
    fn a_new_song_drops_the_preview_and_the_held_press() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(5, Some(3), settled(start));
        state.follow("b", Some(1), settled(start));
        assert_eq!(state.lit(Some(1), true), 1);
        let mut state = state_on("a", Some(3), start);
        state.moved(Some(5));
        state.follow("b", Some(1), start);
        assert_eq!(state.lit(Some(1), true), 1);
    }

    #[test]
    fn an_unloaded_row_draws_empty_stars_and_takes_no_press() {
        let start = Instant::now();
        let mut state = state_on("a", None, start);
        assert_eq!(state.lit(None, true), 0);
        assert_eq!(state.pressed(4, None, settled(start)), None);
        let stars = RatingStars::new("a", None, |_, star| star).glyph(16.0, 2.0);
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(88.0, 42.0));
        assert_eq!(stars.star_at(bounds, Point::new(8.0, 20.0)), None);
    }

    #[test]
    fn a_preview_is_drawn_lighter_than_a_rating() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        assert_eq!(state.shown(Some(3), true), (3, false), "the rating");
        state.moved(Some(5));
        assert_eq!(state.shown(Some(3), true), (5, true));
        state.moved(Some(3));
        assert_eq!(
            state.shown(Some(3), true),
            (3, false),
            "the star the rating ends on is the rating"
        );
        state.pressed(3, Some(3), settled(start));
        assert_eq!(
            state.shown(Some(3), true),
            (2, false),
            "a press's result is the rating on its way"
        );
    }

    #[test]
    fn the_hit_areas_fill_the_gaps_and_the_height() {
        let stars = RatingStars::new("a", Some(0), |_, star| star)
            .glyph(16.0, 2.0)
            .height(42.0)
            .lead(4.0)
            .clear(4.0);
        let bounds = Rectangle::new(Point::new(6.0, 100.0), Size::new(96.0, 42.0));
        let at = |x: f32, y: f32| stars.star_at(bounds, Point::new(10.0 + x, 100.0 + y));
        assert_eq!(at(-0.5, 21.0), None, "the lead before star 1");
        assert_eq!(at(0.0, 0.0), Some(1), "the top corner");
        assert_eq!(at(16.9, 41.0), Some(1), "half the gap after star 1");
        assert_eq!(at(17.1, 21.0), Some(2), "half the gap before star 2");
        assert_eq!(at(87.9, 21.0), Some(5));
        assert_eq!(at(88.5, 21.0), None, "the clear space after star 5");
    }
}
