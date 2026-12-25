//! What a whole view draws, read back as its texts, for the views' lists.
#![allow(dead_code, reason = "the tests of each view's list read them")]

use iced::{Element, Rectangle};

use crate::views::header_row::shown::texts;

/// The texts of a view and where each stands.
pub(super) type Shown = Vec<(String, Rectangle)>;

/// Those of `view` in a pane of 1000 by 700 px.
pub(super) fn texts_of<M>(view: Element<'_, M>, renderer: &iced::Renderer) -> Shown {
    texts(view, 1000.0, 700.0, renderer)
}

/// Where the first that says `text` stands.
pub(super) fn at<'t>(shown: &'t Shown, text: &str) -> Option<&'t Rectangle> {
    let found = shown.iter().find(|(said, _)| said == text);
    found.map(|(_, bounds)| bounds)
}
