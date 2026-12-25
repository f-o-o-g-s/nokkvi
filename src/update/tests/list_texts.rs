//! What a whole view draws, read back as its texts, for the views' lists.

use iced::{Element, Rectangle, Size};

use crate::{test_helpers::click, views::header_row::shown::texts};

/// The pane the views are drawn in.
const PANE: Size = Size::new(1000.0, 700.0);

/// The texts of a view and where each stands.
pub(super) type Shown = Vec<(String, Rectangle)>;

/// Those of `view`.
pub(super) fn texts_of<M>(view: Element<'_, M>, renderer: &iced::Renderer) -> Shown {
    texts(view, PANE.width, PANE.height, renderer)
}

/// What a click in the middle of `bounds` sends from `view`.
pub(super) fn click_at<M>(
    view: Element<'_, M>,
    bounds: &Rectangle,
    renderer: &iced::Renderer,
) -> Vec<M> {
    click(renderer, view, PANE, (bounds.center_x(), bounds.center_y()))
}

/// Where the first that says `text` stands.
pub(super) fn at<'t>(shown: &'t Shown, text: &str) -> Option<&'t Rectangle> {
    let found = shown.iter().find(|(said, _)| said == text);
    found.map(|(_, bounds)| bounds)
}
