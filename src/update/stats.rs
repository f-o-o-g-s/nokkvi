//! The Stats view's numbers: worked out off the UI thread, one run at a time.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::types::{
    history::Day,
    stats::{Stats, work_out},
};
use tracing::{debug, error};

use crate::{Nokkvi, app_message::Message, state::StatsStamp};

impl Nokkvi {
    /// Work the numbers out for the period on show, unless they are there or a
    /// run is on its way: what changed meanwhile is the next one's. For after
    /// every message while the page is drawn.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called once Stats is a view on screen")
    )]
    pub(super) fn settle_stats(&mut self, today: Day) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        let stamp = StatsStamp {
            period: self.stats.period,
            log_revision: self.history.log_revision(),
            today,
        };
        let shown = self.stats.shown.as_ref().map(|(shown, _)| *shown);
        if self.stats.run.is_some() || shown == Some(stamp) || self.stats.failed == Some(stamp) {
            return None;
        }
        let Some(input) = self.history.server_log() else {
            // A log that was emptied has no numbers either.
            self.stats.shown = None;
            return None;
        };
        self.stats.run = Some(stamp);
        Some(self.shell_task(
            move |_| async move {
                let start = std::time::Instant::now();
                let run = move || work_out(&input, stamp.period, stamp.today);
                let stats = tokio::task::spawn_blocking(run).await;
                debug!(" [STATS] {} in {:?}", stamp.period.label(), start.elapsed());
                stats
            },
            move |stats| {
                if let Err(e) = &stats {
                    error!(" [STATS] The numbers can't be worked out: {e}");
                }
                Message::StatsWorkedOut(stamp, stats.ok().map(Arc::new))
            },
        ))
    }

    /// The numbers asked for are here. Those of a period that was left
    /// meanwhile are nobody's.
    pub(crate) fn handle_stats_worked_out(
        &mut self,
        stamp: StatsStamp,
        stats: Option<Arc<Stats>>,
    ) -> Task<Message> {
        if self.stats.run != Some(stamp) {
            return Task::none();
        }
        self.stats.run = None;
        match stats {
            Some(stats) if stamp.period == self.stats.period => {
                self.stats.shown = Some((stamp, stats));
            }
            Some(_) => {}
            None => self.stats.failed = Some(stamp),
        }
        Task::none()
    }
}
