//! Where the parts of a chart stand, in its own room: pure sums.

use iced::{Point, Rectangle, Size};

/// The most grid lines a chart has.
const MOST_LINES: u32 = 4;
/// A bar's part of the room it has.
const WIDEST_BAR: f32 = 48.0;
/// What a bar with a single play still shows.
const LEAST_BAR: f32 = 2.0;
/// Beside the numbers of the grid, on both sides.
const GUTTER_PADDING: f32 = 10.0;
/// Right of the last bar.
const END_PADDING: f32 = 10.0;
/// Between two cells of the hours.
const CELL_GAP: f32 = 2.0;

pub(super) const DAYS: usize = 7;
pub(super) const HOURS: usize = 24;

/// The values the grid lines stand at: at most [`MOST_LINES`], at 1, 2 or 5
/// times a power of ten, none above `most`.
pub(super) fn grid_values(most: u32) -> Vec<u32> {
    let mut decade = 1_u32;
    let step = loop {
        let fits = [1, 2, 5]
            .into_iter()
            .map(|times| decade.saturating_mul(times))
            .find(|step| most / step <= MOST_LINES);
        if let Some(step) = fits {
            break step;
        }
        decade = decade.saturating_mul(10);
    };
    (1..=most / step).map(|line| line * step).collect()
}

/// How the labels under the bars fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Labels {
    Full,
    Short,
    /// The short ones of every so many bars.
    Every(usize),
}

impl Labels {
    /// For slots `slot` px wide, with the widest label of each kind.
    pub(super) fn fitting(slot: f32, full: f32, short: f32) -> Self {
        if full + 6.0 <= slot {
            Self::Full
        } else if short + 3.0 <= slot {
            Self::Short
        } else {
            let every = (1..64_u16).find(|n| short + 6.0 <= slot * f32::from(*n));
            Self::Every(every.map_or(64, usize::from))
        }
    }

    /// Whether the label of `bar` shows. That of the picked one always does,
    /// and those it would run into give way.
    pub(super) fn shows(self, bar: usize, picked: Option<usize>) -> bool {
        match self {
            Self::Full | Self::Short => true,
            Self::Every(every) => match picked {
                Some(picked) if picked == bar => true,
                Some(picked) if picked.abs_diff(bar) < every => false,
                Some(_) | None => bar.is_multiple_of(every),
            },
        }
    }
}

/// The bars in a room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BarsPlan {
    /// Where the bars stand, their base line its lower edge.
    pub plot: Rectangle,
    slot: f32,
    bar: f32,
    count: usize,
    most: u32,
}

impl BarsPlan {
    /// `numbers` is the widest number of the grid, `line` the height of a line
    /// of text.
    pub(super) fn new(room: Size, values: &[u32], numbers: f32, line: f32) -> Self {
        let left = numbers + 2.0 * GUTTER_PADDING;
        // Half a line over the highest grid line's number, one and a half for
        // the labels.
        let (top, foot) = (line * 0.75, line * 1.5);
        let plot = Rectangle {
            x: left,
            y: top,
            width: (room.width - left - END_PADDING).max(1.0),
            height: (room.height - top - foot).max(1.0),
        };
        let slot = plot.width / values.len().max(1) as f32;
        let gap = (slot * 0.08).max(1.0);
        Self {
            plot,
            slot,
            bar: (slot - gap).clamp(1.0, WIDEST_BAR),
            count: values.len(),
            most: values.iter().copied().max().unwrap_or(0),
        }
    }

    pub(super) fn slot(&self) -> f32 {
        self.slot
    }

    /// The middle of bar `index`.
    pub(super) fn middle(&self, index: usize) -> f32 {
        self.plot.x + self.slot * (index as f32 + 0.5)
    }

    /// How far down `value` stands.
    pub(super) fn y_of(&self, value: u32) -> f32 {
        let share = value as f32 / self.most.max(1) as f32;
        self.plot.y + self.plot.height * (1.0 - share)
    }

    /// Bar `index` of `value`; `None` for a bar of nothing.
    pub(super) fn bar(&self, index: usize, value: u32) -> Option<Rectangle> {
        (value > 0).then(|| {
            let foot = self.plot.y + self.plot.height;
            let height = (foot - self.y_of(value)).max(LEAST_BAR);
            Rectangle {
                x: self.middle(index) - self.bar / 2.0,
                y: foot - height,
                width: self.bar,
                height,
            }
        })
    }

    /// The bar whose room holds `at`: over a low bar and on its label too.
    pub(super) fn at(&self, at: Point) -> Option<usize> {
        let from_left = at.x - self.plot.x;
        (from_left >= 0.0 && from_left < self.plot.width && self.slot > 0.0)
            .then_some((from_left / self.slot) as usize)
            .filter(|bar| *bar < self.count)
    }
}

/// The hours of the week in a room: a row per day, a column per hour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HoursPlan {
    pub cells: Rectangle,
}

impl HoursPlan {
    /// `days` is the widest name of a day.
    pub(super) fn new(room: Size, days: f32, line: f32) -> Self {
        let left = days + 2.0 * GUTTER_PADDING;
        Self {
            cells: Rectangle {
                x: left,
                y: GUTTER_PADDING,
                width: (room.width - left - END_PADDING).max(1.0),
                height: (room.height - GUTTER_PADDING - line * 1.5).max(1.0),
            },
        }
    }

    fn pitch(&self) -> Size {
        Size::new(
            self.cells.width / HOURS as f32,
            self.cells.height / DAYS as f32,
        )
    }

    /// Cell `index`: its day times 24, and its hour.
    pub(super) fn cell(&self, index: usize) -> Rectangle {
        let pitch = self.pitch();
        Rectangle {
            x: self.cells.x + pitch.width * (index % HOURS) as f32,
            y: self.cells.y + pitch.height * (index / HOURS) as f32,
            width: (pitch.width - CELL_GAP).max(1.0),
            height: (pitch.height - CELL_GAP).max(1.0),
        }
    }

    pub(super) fn at(&self, at: Point) -> Option<usize> {
        self.cells.contains(at).then(|| {
            let pitch = self.pitch();
            let hour = ((at.x - self.cells.x) / pitch.width) as usize;
            let day = ((at.y - self.cells.y) / pitch.height) as usize;
            day.min(DAYS - 1) * HOURS + hour.min(HOURS - 1)
        })
    }

    /// How many hours lie between two that are named, for names `label` wide.
    pub(super) fn hours_apart(&self, label: f32) -> usize {
        let hour = self.pitch().width;
        [3_u8, 6, 12]
            .into_iter()
            .find(|hours| label + 8.0 <= hour * f32::from(*hours))
            .map_or(HOURS, usize::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Size = Size::new(860.0, 150.0);

    #[test]
    fn the_grid_has_at_most_four_lines_at_round_numbers() {
        for (most, lines) in [
            (0, &[][..]),
            (1, &[1]),
            (4, &[1, 2, 3, 4]),
            (5, &[2, 4]),
            (240, &[50, 100, 150, 200]),
            (3_400, &[1_000, 2_000, 3_000]),
            (4_999, &[1_000, 2_000, 3_000, 4_000]),
            (5_000, &[2_000, 4_000]),
            (26_500, &[10_000, 20_000]),
        ] {
            assert_eq!(grid_values(most), lines, "{most}");
        }
        assert!(grid_values(u32::MAX).len() <= 4);
    }

    #[test]
    fn a_bar_is_as_high_as_its_value_and_one_play_still_shows() {
        let plan = BarsPlan::new(ROOM, &[3_000, 1_500, 1, 0], 40.0, 14.0);
        let high = plan.bar(0, 3_000).expect("a bar");
        let half = plan.bar(1, 1_500).expect("a bar");
        assert!((high.height - plan.plot.height).abs() < 0.01);
        assert!((half.height * 2.0 - high.height).abs() < 0.01);
        assert_eq!(plan.bar(2, 1).map(|bar| bar.height), Some(LEAST_BAR));
        assert_eq!(plan.bar(3, 0), None);
        // All stand on the base line.
        assert!((high.y + high.height - half.y - half.height).abs() < 0.01);
    }

    #[test]
    fn bars_keep_a_gap_and_no_bar_is_wider_than_the_widest() {
        for count in [1, 7, 12, 31, 90] {
            let values = vec![5; count];
            let plan = BarsPlan::new(ROOM, &values, 40.0, 14.0);
            let bar = plan.bar(0, 5).expect("a bar");
            assert!(bar.width <= WIDEST_BAR);
            assert!(plan.slot() - bar.width >= 1.0, "{count}");
        }
    }

    #[test]
    fn a_point_over_a_bars_room_finds_it_and_the_gutter_finds_none() {
        let plan = BarsPlan::new(ROOM, &[1; 12], 40.0, 14.0);
        for bar in 0..12 {
            // High over a low bar, and on its label.
            for y in [plan.plot.y, ROOM.height - 1.0] {
                assert_eq!(plan.at(Point::new(plan.middle(bar), y)), Some(bar));
            }
        }
        assert_eq!(plan.at(Point::new(plan.plot.x - 1.0, 50.0)), None);
        assert_eq!(plan.at(Point::new(ROOM.width - 1.0, 50.0)), None);
    }

    #[test]
    fn labels_turn_short_and_then_few_but_the_picked_ones_stays() {
        assert_eq!(Labels::fitting(70.0, 24.0, 8.0), Labels::Full);
        assert_eq!(Labels::fitting(20.0, 24.0, 8.0), Labels::Short);
        let few = Labels::fitting(5.0, 24.0, 12.0);
        assert_eq!(few, Labels::Every(4));
        let shown = |picked| -> Vec<_> { (0..12).filter(|bar| few.shows(*bar, picked)).collect() };
        assert_eq!(shown(None), [0, 4, 8]);
        assert_eq!(shown(Some(5)), [0, 5]);
    }

    #[test]
    fn every_cell_of_the_hours_is_found_where_it_is_drawn() {
        let plan = HoursPlan::new(Size::new(500.0, 160.0), 24.0, 14.0);
        for index in 0..DAYS * HOURS {
            let cell = plan.cell(index);
            assert_eq!(plan.at(cell.center()), Some(index));
        }
        assert_eq!(plan.at(Point::new(5.0, 50.0)), None);
        assert_eq!(plan.hours_apart(34.0), 3);
        assert_eq!(plan.hours_apart(100.0), 6);
    }
}
