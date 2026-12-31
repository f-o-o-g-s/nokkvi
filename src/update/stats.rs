//! The Stats view's numbers: worked out off the UI thread, one run at a time.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::types::{
    history::Day,
    stats::{Stats, work_out},
};
use tracing::{debug, error};

use super::list_target::{ListTarget, RowKeys};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message},
    state::{StatsRow, StatsStamp},
    views::{StatsAction, StatsMessage},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape},
        list_view::list_metrics,
    },
};

/// Its rows as the shared list takes them (`list_target.rs`).
pub(crate) struct StatsTarget;

impl ListTarget for StatsTarget {
    const VIEW: Option<View> = Some(View::Stats);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.stats_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.stats_page.common)
    }

    /// Always a list: slots of one height can't hold a chart.
    fn shape(app: &Nokkvi) -> Option<ListShape> {
        Some(ListShape {
            albums: false,
            metrics: list_metrics(
                app.list_scale(),
                app.settings.list_row_height,
                app.settings.list_spacing,
            ),
        })
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (app.stats.rows.revision(), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        (app.stats.rows.iter())
            .map(|row| ListItem {
                key: match row {
                    StatsRow::Top(place) => {
                        let id = (app.stats.top().get(*place)).map(|top| (&top.id, &top.name));
                        RowKeys::key_of((app.stats.tab, id))
                    }
                    row => RowKeys::key_of(std::mem::discriminant(row)),
                },
                ..ListItem::default()
            })
            .collect()
    }

    fn on_show(_app: &mut Nokkvi) -> Task<Message> {
        Task::none()
    }
}

impl Nokkvi {
    pub(crate) fn handle_stats(&mut self, msg: StatsMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, View::Stats) {
            return task;
        }
        if let StatsMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }
        match self.stats_page.update(msg, &self.stats) {
            StatsAction::Refresh => self.handle_load_history(),
            StatsAction::CenterOnPlaying => {
                Task::done(Message::Hotkey(HotkeyMessage::CenterOnPlaying))
            }
            StatsAction::None => Task::none(),
        }
    }

    /// Work the numbers out for the period on show, unless they are there or a
    /// run is on its way: what changed meanwhile is the next one's. For after
    /// every message while the page is drawn.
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
