//! The app's own mark, the themed longship, as a glyph: the application
//! menu's button wears it wherever it is drawn (the bars, a Navigation pane,
//! the player bar, the Now Playing card).
//!
//! It is always drawn in its own colours, never in a cell's ink: rendered
//! over every bundled theme, one silhouette was a blob on every ground, while
//! the logo's outline and its pale sail between them read on all of them (the
//! accent of an open button included).

use iced::{
    Length,
    widget::svg::{Handle, Svg},
};

use crate::theme;

/// The logo's handle, kept until the active theme changes: the button is drawn
/// every frame, and each build rewrites the whole SVG in the theme's colours.
pub(crate) fn handle() -> Handle {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<Option<(u64, Handle)>> = const { RefCell::new(None) };
    }
    let generation = theme::theme_generation();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((built_for, handle)) if *built_for == generation => handle.clone(),
            Some(_) | None => {
                let handle =
                    Handle::from_memory(crate::embedded_svg::themed_logo_svg().into_bytes());
                *cache = Some((generation, handle.clone()));
                handle
            }
        }
    })
}

/// The logo, `size` square.
pub(crate) fn app_logo<'a>(size: f32) -> Svg<'a> {
    iced::widget::svg(handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
}

/// The logo's size in a button whose shorter side is `cell`: larger than a
/// line icon there, having more in it to make out.
pub(crate) const fn size_in(cell: f32) -> f32 {
    if cell >= 36.0 {
        24.0
    } else if cell >= 30.0 {
        22.0
    } else {
        20.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_fills_its_button_but_stays_inside() {
        // One Strip's line, the player bar, the two bars' cells, the card.
        let sizes = [37.0, 44.0, 32.0, 31.0, 28.0].map(size_in);
        assert_eq!(sizes, [24.0, 24.0, 22.0, 22.0, 20.0]);
    }

    #[test]
    fn a_theme_change_rebuilds_the_logo_and_nothing_else_does() {
        let _guard = theme::THEME_MODE_LOCK.lock();
        let same_build = |a: &Handle, b: &Handle| std::ptr::eq(a.data(), b.data());
        let before = handle();
        assert!(same_build(&handle(), &before));
        theme::bump_theme_generation();
        let after = handle();
        assert!(!same_build(&after, &before));
        assert!(same_build(&handle(), &after));
    }
}
