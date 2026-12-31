//! A made-up log for tests, and what it adds up to.

use super::{Period, PlaysInput, Recap, Stats, recap as recap_of, work_out};
use crate::types::history::Day;

/// The day the samples are read on.
pub const TODAY: Day = Day::new(2026, 12, 30);

/// The made-up plays.
pub fn input() -> PlaysInput {
    PlaysInput::default()
}

/// 2026 of [`input`].
pub fn stats() -> Stats {
    work_out(&input(), Period::Year(2026), TODAY)
}

/// The recap of the same year.
pub fn recap() -> Recap {
    recap_of(&input(), 2026, TODAY).unwrap_or_default()
}
