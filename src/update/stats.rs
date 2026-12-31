//! The Stats view's numbers: worked out off the UI thread, one run at a time.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::types::stats::Stats;

use crate::{Nokkvi, app_message::Message, state::StatsStamp};

impl Nokkvi {
    /// The numbers asked for are here.
    pub(crate) fn handle_stats_worked_out(
        &mut self,
        stamp: StatsStamp,
        stats: Arc<Stats>,
    ) -> Task<Message> {
        self.stats.run = None;
        self.stats.shown = Some((stamp, stats));
        Task::none()
    }
}
