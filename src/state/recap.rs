//! Your Year: the recap on show.

use std::sync::Arc;

use nokkvi_data::types::stats::Recap;

#[derive(Debug, Default)]
pub struct RecapState {
    /// The year's numbers; `None` while it is closed.
    pub open: Option<Arc<Recap>>,
}
