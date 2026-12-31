//! How tall the page's own rows are. The layout reserves them
//! (`update/stats.rs`) and the page draws in them.

use crate::{
    theme,
    widgets::{
        list_layout::ListMetrics,
        slot_list::{SlotListRowMetrics, slot_card_padding},
    },
};

/// Under this width, at the smallest letters, the tiles stand two in a row.
const FOUR_TILES_FROM: f32 = 640.0;

/// Sizes of what stands on the page beside the lists' own rows, in the letters
/// those have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StatsSizes {
    pub title: f32,
    pub small: f32,
    /// A tile's number.
    pub figure: f32,
    /// Between two rows, and between two tiles: rounded mode's cards.
    pub gap: f32,
    pub period: f32,
    pub heading: f32,
    pub tile: f32,
    /// The chart in its box, without its heading.
    pub chart: f32,
    /// The hours of the week in their box, without their heading.
    pub hours: f32,
    grow: f32,
    pixel: f32,
}

impl StatsSizes {
    pub(crate) fn of(metrics: &ListMetrics) -> Self {
        let row = SlotListRowMetrics::from_row(metrics.letters);
        let gap = if theme::is_rounded_mode() {
            slot_card_padding().y()
        } else {
            0.0
        };
        // 1 at the smallest Row Density.
        let grow = (row.title_size / 12.0).max(1.0);
        Self {
            title: row.title_size,
            small: row.metadata_size,
            figure: (row.title_size * 1.6).round(),
            gap,
            period: 38.0 * grow,
            heading: 30.0 * grow,
            tile: 56.0 * grow,
            // Half as fast as the letters, or it would fill the page alone.
            chart: 158.0 * (1.0 + grow) / 2.0,
            hours: 150.0 * (1.0 + grow) / 2.0,
            grow,
            pixel: metrics.pixel,
        }
    }

    /// How many tiles stand side by side in a list `width` px wide.
    pub(crate) fn tiles_in_a_row(&self, width: f32) -> usize {
        if width < FOUR_TILES_FROM * self.grow {
            2
        } else {
            4
        }
    }

    /// A line of plain words under a heading.
    pub(crate) fn note(&self) -> f32 {
        self.period * 2.0
    }

    /// The room `tiles` of them take.
    pub(crate) fn tiles_height(&self, tiles: usize, in_a_row: usize) -> f32 {
        tiles.div_ceil(in_a_row.max(1)) as f32 * (self.tile + self.gap)
    }

    /// `height` in whole screen pixels.
    pub(crate) fn whole(&self, height: f32) -> f32 {
        (height / self.pixel).round() * self.pixel
    }
}
