//! Five stars for one song, on the Now Playing card: a press on star N rates
//! the song N, or one less where its rating already ends on N
//! (`compute_rating_toggle`, what every list does); the pointer on star N
//! previews what a press there sets.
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
//!   off, a pixel's move on it previewed taking it off again);
//! - for [`SONG_CHANGE_GRACE`] after the song they show changes, a press
//!   rates the song shown before (the one it was aimed at: nobody reads a
//!   new song and aims a star at it that fast), which the root names in a
//!   toast, and never the new one; a song shown for less than the grace is
//!   skipped over;
//! - a preview is drawn only while `draw`'s own cursor is over the stars (a
//!   hidden card's gate passes none);
//! - a left press or a touch acts, and is captured, at the press; the wheel
//!   and the right button pass through (the card's volume and menu).
//!
//! A preview draws lighter ([`PREVIEW_ALPHA`]) only the stars a press there
//! would change, the ones it adds or takes off; those it leaves alone stay
//! whole. So rated 3 with the pointer on 5, three whole and two lighter; on
//! 3 from 5, the same; on the star the rating ends on, that one star (a
//! press takes it off). The pointer passing over never hides the rating in
//! force or reads as a saved one. A press's held result is drawn whole: it
//! is the rating on its way.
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

/// How long after the song changes a press on the stars rates the song
/// before it, the one it was aimed at.
pub(crate) const SONG_CHANGE_GRACE: Duration = Duration::from_millis(300);

/// The fill of a star a press would add or take off, as a share of a rated
/// star's: lighter, so a preview never passes for a saved rating.
pub(crate) const PREVIEW_ALPHA: f32 = 0.55;

const FILLED_SVG: &str = "assets/icons/star-filled.svg";
const OUTLINE_SVG: &str = "assets/icons/star.svg";

/// The width of five stars and the gaps between them: the lists' rating
/// row's sum.
pub(crate) fn span(glyph: f32, gap: f32) -> f32 {
    crate::widgets::slot_list::star_row_intrinsic_width(glyph, gap)
}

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
            gap: crate::widgets::slot_list::STAR_ROW_SPACING,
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

    /// The star whose hit area holds `at`: each takes half of the gap on
    /// either side, the first and last their outer edges.
    fn star_at(&self, bounds: Rectangle, at: Point) -> Option<u8> {
        let x = at.x - bounds.x - self.lead;
        let span = span(self.glyph, self.gap);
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

/// What a press on the stars rates.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Press {
    /// The song they show, set to these stars.
    Shown(u8),
    /// Inside the grace after a song change: the song shown before, the one
    /// the press was aimed at (the root reads its rating and names it).
    Before(String),
}

/// The stars' hover, held in the tree, so a move sends no message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct State {
    song: Option<String>,
    /// The song shown before the last change, which a press inside the
    /// grace rates: the last one shown for at least the grace.
    before: Option<String>,
    /// When the song last changed: inside [`SONG_CHANGE_GRACE`] a press
    /// rates the song before.
    changed: Option<Instant>,
    /// The star the pointer previews.
    hover: Option<u8>,
    held: Option<Held>,
}

impl State {
    /// Take in the song and rating the card now draws: a new song drops the
    /// preview and the held press and starts the grace, keeping the song it
    /// replaces as the one before where that was shown for the grace (a song
    /// gone sooner was never aimed at); the rating a held press waits for
    /// shows in place of the press's result.
    fn follow(&mut self, song: &str, rating: Option<u8>, now: Instant) {
        if self.song.as_deref() != Some(song) {
            let before = if self.settled(now) {
                self.song.take()
            } else {
                self.before.take()
            };
            *self = Self {
                song: Some(song.to_owned()),
                before,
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

    /// What a press on `star` rates: inside the grace after a song change,
    /// the song before (no held result: the stars keep the new song's
    /// rating), or nothing where there is none; else the song shown, at
    /// `rating`, held at the stars it sets (`None` while its row is not
    /// loaded: no press).
    fn pressed(&mut self, star: u8, rating: Option<u8>, now: Instant) -> Option<Press> {
        self.hover = None;
        if !self.settled(now) {
            return self.before.clone().map(Press::Before);
        }
        let current = rating?;
        let shows = toggle(current, star);
        self.held = Some(Held {
            star,
            shows: Some(shows),
            from: rating,
        });
        Some(Press::Shown(shows))
    }

    /// Whether the song shown has been shown for [`SONG_CHANGE_GRACE`] (new
    /// stars count as settled: nothing drew stars before them).
    fn settled(&self, now: Instant) -> bool {
        self.changed
            .is_none_or(|changed| now.saturating_duration_since(changed) >= SONG_CHANGE_GRACE)
    }

    /// What the stars draw: a held press's result until its rating lands,
    /// else the preview's, else the rating; the first two only while the
    /// pointer is over the stars.
    fn shown(&self, rating: Option<u8>, over: bool) -> Lit {
        match (over, self.held, self.hover, rating) {
            (
                true,
                Some(Held {
                    shows: Some(shows), ..
                }),
                _,
                _,
            ) => Lit::whole(shows),
            // Lighter only where a press would change a star: the stars
            // it leaves alone stay whole.
            (true, None, Some(star), Some(rated)) => {
                let after = toggle(rated, star);
                Lit {
                    solid: rated.min(after),
                    lit: rated.max(after),
                }
            }
            // Off the stars, with no preview, an unloaded row, or on the
            // pressed star once its rating landed: the rating in force.
            (false, _, _, _)
            | (true, Some(Held { shows: None, .. }), _, _)
            | (true, None, None, _)
            | (true, None, Some(_), None) => Lit::whole(rating.unwrap_or(0)),
        }
    }
}

/// What a press on `star` sets a song rated `rated` to: the star, or one
/// less where the rating ends on it (`compute_rating_toggle`).
fn toggle(rated: u8, star: u8) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a toggle of two star counts is one of them or one less"
    )]
    let stars = compute_rating_toggle(usize::from(rated), usize::from(star)) as u8;
    stars
}

/// What the stars draw: stars `1..=solid` whole, then up to `lit` lighter
/// ([`PREVIEW_ALPHA`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lit {
    solid: u8,
    lit: u8,
}

impl Lit {
    const fn whole(stars: u8) -> Self {
        Self {
            solid: stars,
            lit: stars,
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
            Length::Fixed(self.lead + span(self.glyph, self.gap) + self.clear),
            Length::Fixed(self.height),
        )
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &iced::Renderer, limits: &Limits) {
        tree.size = limits.resolve(
            Length::Fixed(self.lead + span(self.glyph, self.gap) + self.clear),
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
            // A touch through the cursor too (the window moves it to the
            // finger): a hidden card's gate passes none, and a scaled pane
            // maps it into the card, neither of which touches the event.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => cursor.position_over(bounds),
            _ => None,
        };
        let Some(star) = press_at.and_then(|at| self.star_at(bounds, at)) else {
            return;
        };
        shell.capture_event();
        match state.pressed(star, self.rating, Instant::now()) {
            Some(Press::Shown(_)) => shell.publish((self.on_rate)(self.song.clone(), star)),
            Some(Press::Before(song)) => shell.publish((self.on_rate)(song, star)),
            None => {}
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
        let Lit { solid, lit } = state.shown(self.rating, cursor.is_over(bounds));
        let top = bounds.y + (bounds.height - self.glyph) / 2.0;
        // The svg renderer tints with the colour's RGB alone: a lighter fill
        // goes through the opacity.
        let svg = |handle: &Handle, color, opacity| Svg {
            handle: handle.clone(),
            color: Some(color),
            rotation: Radians(0.0),
            opacity,
        };
        for star in 1..=5u8 {
            let glyph = Rectangle {
                x: bounds.x + self.lead + f32::from(star - 1) * (self.glyph + self.gap),
                y: top,
                width: self.glyph,
                height: self.glyph,
            };
            if star <= lit {
                let opacity = if star <= solid { 1.0 } else { PREVIEW_ALPHA };
                renderer.draw_svg(svg(&self.filled, self.fill, opacity), glyph, bounds);
            }
            renderer.draw_svg(svg(&self.outline, self.ink, 1.0), glyph, bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl State {
        /// The last star drawn at all, whole or lighter.
        fn lit(&self, rating: Option<u8>, over: bool) -> u8 {
            self.shown(rating, over).lit
        }

        /// `(solid, lit)`: stars `1..=solid` drawn whole, the rest up to
        /// `lit` lighter.
        fn drawn(&self, rating: Option<u8>, over: bool) -> (u8, u8) {
            let Lit { solid, lit } = self.shown(rating, over);
            (solid, lit)
        }
    }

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
        let mut state = state_on("a", Some(0), start);
        assert_eq!(state.lit(Some(0), true), 0);
        assert!(state.moved(Some(5)));
        assert_eq!(state.lit(Some(0), true), 5);
        assert!(state.moved(Some(1)));
        assert_eq!(state.lit(Some(0), true), 1);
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
        assert_eq!(
            state.pressed(5, Some(3), settled(start)),
            Some(Press::Shown(5))
        );
        let mut state = state_on("a", Some(3), start);
        assert_eq!(
            state.pressed(3, Some(3), settled(start)),
            Some(Press::Shown(2))
        );
        let mut state = state_on("a", Some(1), start);
        assert_eq!(
            state.pressed(1, Some(1), settled(start)),
            Some(Press::Shown(0))
        );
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
        assert_eq!(
            state.pressed(3, Some(3), settled(start)),
            Some(Press::Shown(2))
        );
        state.follow("a", Some(2), settled(start));
        assert!(
            !state.moved(Some(3)),
            "a pixel's move on the pressed star previews nothing"
        );
        assert_eq!(
            state.drawn(Some(2), true),
            (2, 2),
            "not three pale stars, as if the click were undone"
        );
        assert!(state.moved(Some(4)), "another star previews again");
        assert_eq!(state.drawn(Some(2), true), (2, 4));
        assert!(state.moved(Some(3)));
        assert_eq!(
            state.drawn(Some(2), true),
            (2, 3),
            "back on the pressed star after another, it previews"
        );
    }

    #[test]
    fn another_star_before_the_rating_lands_previews_it() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(5, Some(3), settled(start));
        assert!(state.moved(Some(2)));
        // Against the rating in force until the press's lands.
        assert_eq!(state.drawn(Some(3), true), (2, 3));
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
        assert_eq!(state.drawn(Some(3), true), (3, 3), "the rating in force");
    }

    #[test]
    fn a_second_press_on_the_same_star_toggles_from_the_new_rating() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(3, Some(3), settled(start));
        state.follow("a", Some(2), settled(start));
        assert_eq!(
            state.pressed(3, Some(2), settled(start)),
            Some(Press::Shown(3))
        );
        assert_eq!(state.drawn(Some(2), true), (3, 3));
    }

    #[test]
    fn leaving_the_stars_drops_a_held_press() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        state.pressed(5, Some(3), settled(start));
        state.moved(None);
        assert_eq!(state.lit(Some(3), true), 3);
    }

    /// Inside the grace a press rates the song shown before the change, the
    /// one it was aimed at (nobody reads a new song and aims a star at it in
    /// 300 ms), never the new one; after it, the song shown.
    #[test]
    fn a_press_just_after_the_song_changes_rates_the_song_before() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        let changed = settled(start);
        state.follow("b", Some(1), changed);
        state.moved(Some(4));
        assert_eq!(
            state.pressed(4, Some(1), changed + Duration::from_millis(299)),
            Some(Press::Before("a".into()))
        );
        assert_eq!(
            state.drawn(Some(1), true),
            (1, 1),
            "no held result: the stars keep the new song's rating"
        );
        assert_eq!(
            state.pressed(4, Some(1), changed + SONG_CHANGE_GRACE),
            Some(Press::Shown(4))
        );
    }

    /// A song shown for less than the grace is never what a press was aimed
    /// at: two quick changes leave the press on the song before both.
    #[test]
    fn a_song_shown_under_the_grace_is_skipped_over() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        let first = settled(start);
        state.follow("b", Some(1), first);
        let second = first + Duration::from_millis(100);
        state.follow("c", Some(2), second);
        assert_eq!(
            state.pressed(4, Some(2), second + Duration::from_millis(50)),
            Some(Press::Before("a".into()))
        );
    }

    /// A new song's row not loaded yet does not stop a press in the grace
    /// reaching the song before.
    #[test]
    fn a_press_in_the_grace_needs_no_rating_of_the_new_song() {
        let start = Instant::now();
        let mut state = state_on("a", Some(3), start);
        let changed = settled(start);
        state.follow("b", None, changed);
        assert_eq!(
            state.pressed(2, None, changed + Duration::from_millis(10)),
            Some(Press::Before("a".into()))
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
        assert_eq!(state.drawn(Some(3), true), (3, 3), "the rating");
        state.moved(Some(5));
        assert_eq!(state.drawn(Some(3), true), (3, 5));
        state.moved(Some(3));
        assert_eq!(
            state.drawn(Some(3), true),
            (2, 3),
            "on the star the rating ends on, that star: a press takes it off"
        );
        state.pressed(3, Some(3), settled(start));
        assert_eq!(
            state.drawn(Some(3), true),
            (2, 2),
            "a press's result is the rating on its way"
        );
    }

    /// Lighter means "a press here changes this star": the stars a press
    /// would leave alone stay whole; the ones it would add or take off are
    /// lighter.
    #[test]
    fn only_the_stars_a_press_would_change_are_lighter() {
        let start = Instant::now();
        // (rating, pointer on) -> (whole, last drawn)
        let cases = [
            ((0, 2), (0, 2)),
            ((0, 3), (0, 3)),
            ((0, 5), (0, 5)),
            ((3, 2), (2, 3)),
            ((3, 3), (2, 3)),
            ((3, 5), (3, 5)),
            ((5, 2), (2, 5)),
            ((5, 3), (3, 5)),
            ((5, 5), (4, 5)),
        ];
        for ((rating, on), want) in cases {
            let mut state = state_on("a", Some(rating), start);
            state.moved(Some(on));
            assert_eq!(
                state.drawn(Some(rating), true),
                want,
                "rated {rating}, the pointer on star {on}"
            );
        }
    }

    #[test]
    fn a_press_and_its_rest_are_whole() {
        let start = Instant::now();
        let mut state = state_on("a", Some(5), start);
        state.moved(Some(3));
        state.pressed(3, Some(5), settled(start));
        assert_eq!(state.drawn(Some(5), true), (3, 3), "the result on its way");
        state.follow("a", Some(3), settled(start));
        assert!(!state.moved(Some(3)));
        assert_eq!(state.drawn(Some(3), true), (3, 3), "at rest on it");
    }

    #[test]
    fn an_unloaded_row_draws_no_preview() {
        let mut state = state_on("a", Some(3), Instant::now());
        state.moved(Some(5));
        assert_eq!(state.drawn(None, true), (0, 0));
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
