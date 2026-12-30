//! Progressive queue append handler — chains paginated song fetches into the queue.

use std::time::Duration;

use anyhow::Context as _;
use iced::Task;
use nokkvi_data::types::library_query::LibraryQuery;
use tracing::debug;

use crate::{
    Nokkvi,
    app_message::Message,
    update::components::{error_toast_then, session_expired_message},
};

/// How long one page may take. A server that takes the request and never
/// answers otherwise left the queue "still loading" for good, which keeps it
/// from being saved.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);

impl Nokkvi {
    /// Chain-load songs page by page into the queue.
    ///
    /// Each invocation fetches one page, appends it to the queue, refreshes the UI,
    /// and (if more pages remain) emits the next `ProgressiveQueueAppendPage` message.
    /// A generation counter guards against stale chains from superseded play actions.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the ProgressiveQueueAppendPage message fields 1:1 for this single-caller handler"
    )]
    pub(crate) fn handle_progressive_queue_append_page(
        &self,
        sort_mode: String,
        sort_order: String,
        search_query: Option<String>,
        filter: Option<nokkvi_data::types::filter::LibraryFilter>,
        offset: usize,
        total_count: usize,
        generation: u64,
    ) -> Task<Message> {
        // Stale generation check: if a newer play-from-songs has started,
        // this chain is obsolete — stop silently.
        if !self
            .library
            .progressive_queue_generation
            .is_current(generation)
        {
            debug!(
                "📄 Progressive queue: stale chain (gen {} vs current {}), cancelling",
                generation,
                self.library.progressive_queue_generation.current()
            );
            return Task::none();
        }

        let search_q = search_query.clone();
        let sort_m = sort_mode.clone();
        let sort_o = sort_order.clone();
        let filter_c = filter.clone();
        let page_size = self.settings.library_page_size.to_usize();
        let chain_generation = self.library.progressive_queue_generation.clone();
        let failed_generation = chain_generation.clone();
        let fetch_task = self.shell_task(
            move |shell| async move {
                let library_ids = shell.active_library_ids_vec();
                let query = LibraryQuery {
                    sort_mode: &sort_m,
                    sort_order: &sort_o,
                    search_query: search_q.as_deref(),
                    filter: filter_c.as_ref(),
                    library_ids: &library_ids,
                };
                let songs = shell.songs();
                let page = songs.load_raw_songs_page_with_libraries(&query, offset, page_size);
                let songs = tokio::time::timeout(PAGE_TIMEOUT, page)
                    .await
                    .context("the server did not answer in time")??;
                // A queue replacement during the fetch bumped the shared
                // generation: this page belongs to the replaced queue.
                if !chain_generation.is_current(generation) {
                    return Ok(None);
                }
                let count = songs.len();
                // Appending in shuffle mode invalidates the engine's
                // pre-buffered next-track decoder — discharge against
                // the engine immediately so the next gapless prep
                // picks the right song from the freshly-extended order.
                let effect = shell.queue().add_songs(songs).await;
                effect.apply_to(&shell.audio_engine()).await;
                Ok(Some(count))
            },
            move |result: Result<Option<usize>, anyhow::Error>| match result {
                Ok(None) => {
                    debug!("📄 Progressive queue: dropped a page fetched for a replaced queue");
                    Message::NoOp
                }
                Ok(Some(count)) => {
                    let new_offset = offset + count;
                    debug!(
                        "📄 Progressive queue: appended {} songs ({}→{} of {})",
                        count, offset, new_offset, total_count
                    );
                    if count == 0 || new_offset >= total_count {
                        // Done — clear progressive loading target, then refresh queue UI
                        Message::ProgressiveQueueDone { generation }
                    } else {
                        // Chain next page fetch (LoadQueue fires first via batch)
                        Message::ProgressiveQueueAppendPage {
                            sort_mode,
                            sort_order,
                            search_query,
                            filter,
                            offset: new_offset,
                            total_count,
                            generation,
                        }
                    }
                }
                Err(e) => {
                    tracing::error!(" Progressive queue failed: {e:#}");
                    if let Some(expired) = session_expired_message(&e) {
                        return expired;
                    }
                    // Clear target and refresh what we have
                    let done = Message::ProgressiveQueueDone { generation };
                    if !failed_generation.is_current(generation) {
                        return done;
                    }
                    // Said, because the queue looks whole from here on.
                    error_toast_then(
                        format!("Only {offset} of {total_count} songs came into the queue: {e:#}"),
                        done,
                    )
                }
            },
        );
        // Refresh queue UI with what's been loaded so far, then fetch next page
        Task::batch(vec![Task::done(Message::LoadQueue), fetch_task])
    }
}
