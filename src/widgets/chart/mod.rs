//! The two charts of Stats and Your Year: bars, and plays by weekday and hour.
//! Colors come from the theme alone.

use iced::{Element, Length, Widget as _, widget::Space};

/// Bars side by side from one base line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bars<'a> {
    pub(crate) values: &'a [u32],
    /// What stands under each.
    pub(crate) labels: &'a [String],
    pub(crate) height: f32,
}

/// Plays by weekday (Sunday first) and hour of the day.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HourGrid<'a> {
    pub(crate) plays: &'a [[u32; 24]; 7],
    pub(crate) height: f32,
}

/// `picked` is the bar in the brighter accent.
#[expect(dead_code, reason = "Stats draws with it once it is a view")]
pub(crate) fn bars<'a, M: 'a>(
    bars: Bars<'a>,
    picked: Option<usize>,
    on_pick: fn(usize) -> M,
) -> Element<'a, M> {
    let _ = (bars.values, bars.labels, picked, on_pick);
    Space::new().width(Length::Fill).height(bars.height).boxed()
}

/// Cells are numbered day by day: `weekday * 24 + hour`.
#[expect(dead_code, reason = "Stats draws with it once it is a view")]
pub(crate) fn hour_grid<'a, M: 'a>(
    grid: HourGrid<'a>,
    picked: Option<usize>,
    on_pick: fn(usize) -> M,
) -> Element<'a, M> {
    let _ = (grid.plays, picked, on_pick);
    Space::new().width(Length::Fill).height(grid.height).boxed()
}
