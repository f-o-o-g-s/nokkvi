//! Five queue verbs that consume `Vec<Song>` and dispatch to existing
//! `QueueService` / `PlaybackController` primitives.
//!
//! Borrowed from `AppService` via `app.queue_orchestrator()` — like
//! `LibraryOrchestrator`, holds only references.

use anyhow::Result;
use tracing::debug;

use crate::{
    backend::{playback_controller::PlaybackController, queue::QueueService},
    types::song::Song,
};

/// Where playback starts within the resolved songs for [`QueueVerb::Play`].
#[derive(Debug, Clone, Copy)]
pub enum StartPosition {
    /// Start at the first song.
    First,
    /// Start at a specific index. Out-of-range indices are clamped to the
    /// last song downstream by `PlaybackController::play_songs_from_index`.
    Index(usize),
    /// Start at a uniformly random index (roulette picks).
    Random,
}

/// Queue-mutation verb selecting which [`QueueOrchestrator`] primitive a
/// resolved `Vec<Song>` is handed to. Paired with
/// `crate::types::song_source::SongSource` by `AppService::dispatch`, the
/// single source-verb entry point behind every public
/// `play_*` / `add_*` / `insert_*` / `play_next_*` wrapper.
#[derive(Debug, Clone, Copy)]
pub enum QueueVerb {
    /// Replace the queue and start playback at [`StartPosition`].
    Play(StartPosition),
    /// Append without changing playback state.
    Enqueue,
    /// Append, then jump-play the first newly-appended song.
    EnqueueAndPlay,
    /// Insert at an explicit queue position.
    InsertAt(usize),
    /// Insert right after the currently playing track.
    PlayNext,
}

pub struct QueueOrchestrator<'a> {
    queue: &'a QueueService,
    playback: &'a PlaybackController,
}

impl<'a> QueueOrchestrator<'a> {
    pub(crate) fn new(queue: &'a QueueService, playback: &'a PlaybackController) -> Self {
        Self { queue, playback }
    }

    /// Replace queue with `songs`, set current to `start_index`, start playback.
    /// Mirrors today's `play_album` etc. — the universal "play this entity now" verb.
    pub async fn play(&self, songs: Vec<Song>, start_index: usize) -> Result<()> {
        self.playback
            .play_songs_from_index(songs, start_index)
            .await
    }

    /// Append to queue without changing playback state.
    /// Mirrors today's `add_*_to_queue` family. The songs go ahead of the
    /// Autoplay rows that have not played yet, with shuffle off
    /// ([`QueueService::add_songs`]).
    ///
    /// Appending in shuffle mode shifts the `order[]` permutation, so
    /// the engine's pre-buffered next-track decoder is now stale —
    /// discharge the returned [`NextTrackResetEffect`] against the
    /// engine before returning.
    ///
    /// [`NextTrackResetEffect`]: crate::types::NextTrackResetEffect
    pub async fn enqueue(&self, songs: Vec<Song>) -> Result<()> {
        let effect = self.queue.add_songs(songs).await;
        effect.apply_to(&self.playback.audio_engine()).await;
        Ok(())
    }

    /// Append (like [`Self::enqueue`], ahead of pending Autoplay rows), then
    /// jump-play the first newly-appended row, addressed by the `entry_id`
    /// the append handed out. Mirrors today's `add_*_and_play` family.
    pub async fn enqueue_and_play(&self, songs: Vec<Song>) -> Result<()> {
        if songs.is_empty() {
            return Ok(());
        }
        let appended = self.queue.enqueue_songs(songs).await;
        appended
            .effect
            .apply_to(&self.playback.audio_engine())
            .await;
        match appended.first_entry_id {
            Some(entry_id) => self.playback.play_entry_from_queue(entry_id).await,
            None => Ok(()),
        }
    }

    /// Insert at an explicit position.
    /// Mirrors today's `insert_*_at_position` family.
    pub async fn insert_at(&self, songs: Vec<Song>, position: usize) -> Result<()> {
        let effect = self.queue.insert_songs_at(position, songs).await;
        effect.apply_to(&self.playback.audio_engine()).await;
        Ok(())
    }

    /// Insert immediately after the current song (single splice).
    /// Mirrors today's `play_next_*` family + the `QueueOrchestrator::play_next`
    /// verb / the former private `AppService::play_next_songs` helper.
    /// Preserves that helper's empty-input rejection and debug log verbatim.
    pub async fn play_next(&self, songs: Vec<Song>) -> Result<()> {
        if songs.is_empty() {
            return Err(anyhow::anyhow!("No songs to add"));
        }
        let count = songs.len();

        let current_idx = self.queue.current_index().await;
        let target = current_idx.map_or(0, |i| i + 1);

        let effect = self.queue.insert_songs_at(target, songs).await;
        effect.apply_to(&self.playback.audio_engine()).await;
        debug!(
            "⏭ Inserted {} songs as play-next at position {}",
            count, target
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use anyhow::Result;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        backend::{auth::AuthGateway, settings::SettingsService},
        services::{state_storage::StateStorage, task_manager::TaskManager},
    };

    /// Test fixture — real `QueueService` + real `PlaybackController` over
    /// tempfile-backed `StateStorage`. The audio engine is constructed but
    /// never asked to play, so PipeWire is not touched (mirrors the safe
    /// pattern in the services/playback.rs test module: `CustomAudioEngine::new()`
    /// constructed but never played).
    struct Fixture {
        _temp: TempDir,
        queue: QueueService,
        playback: PlaybackController,
    }

    async fn fixture() -> Result<Fixture> {
        let temp = tempfile::tempdir()?;
        let storage_q = StateStorage::new(temp.path().join("queue.redb"))?;
        let storage_s = StateStorage::new(temp.path().join("settings.redb"))?;
        let auth = AuthGateway::new()?;
        let queue = QueueService::new(
            auth,
            storage_q,
            crate::types::stream_quality::StreamQuality::default(),
        )?;
        let settings = SettingsService::new(storage_s)?;
        let tm = Arc::new(TaskManager::new());
        let (playback, _loop_rx, _qc_rx) =
            PlaybackController::new(queue.clone(), settings, tm).await?;
        Ok(Fixture {
            _temp: temp,
            queue,
            playback,
        })
    }

    fn make_songs(ids: &[&str]) -> Vec<Song> {
        ids.iter()
            .map(|id| Song::test_default(id, &format!("Song {id}")))
            .collect()
    }

    async fn queue_ids(fx: &Fixture) -> Vec<String> {
        fx.queue.rows().await.iter().map(|s| s.id.clone()).collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn enqueue_appends_without_changing_current() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        let _ = fx.queue.set_queue(make_songs(&["a", "b"]), Some(0)).await;
        let before_current = fx.queue.current_index().await;

        orch.enqueue(make_songs(&["c", "d"])).await?;

        assert_eq!(queue_ids(&fx).await, vec!["a", "b", "c", "d"]);
        assert_eq!(fx.queue.current_index().await, before_current);
        Ok(())
    }

    /// "Add to Queue" (and every verb that ends in `enqueue`) lands ahead
    /// of the Autoplay rows that have not played yet.
    #[tokio::test(flavor = "current_thread")]
    async fn enqueue_goes_ahead_of_pending_autoplay_rows() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        let _ = fx.queue.set_queue(make_songs(&["a", "b"]), Some(0)).await;
        let _ = fx
            .queue
            .queue_manager()
            .lock()
            .await
            .append_autoplay_songs(make_songs(&["x", "y"]));
        orch.enqueue(make_songs(&["c"])).await?;

        assert_eq!(queue_ids(&fx).await, vec!["a", "b", "c", "x", "y"]);
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn insert_at_passes_position_through() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        let _ = fx
            .queue
            .set_queue(make_songs(&["a", "b", "c"]), Some(0))
            .await;
        orch.insert_at(make_songs(&["x", "y"]), 1).await?;

        assert_eq!(queue_ids(&fx).await, vec!["a", "x", "y", "b", "c"]);
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn play_next_inserts_at_current_plus_one() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        // Current index 1 ("b" is playing) — play_next inserts at 2.
        let _ = fx
            .queue
            .set_queue(make_songs(&["a", "b", "c"]), Some(1))
            .await;
        orch.play_next(make_songs(&["x"])).await?;

        assert_eq!(queue_ids(&fx).await, vec!["a", "b", "x", "c"]);
        Ok(())
    }

    /// Every edit that puts a song right behind the playing one throws away
    /// the song that was prepared before it. Kept, the old next song plays at
    /// the coming join and the edit is skipped over.
    #[tokio::test(flavor = "current_thread")]
    async fn an_edit_behind_the_playing_song_drops_the_prepared_next_song() -> Result<()> {
        for edit in ["Play Next", "a drop into the queue", "Add to Queue"] {
            let fx = fixture().await?;
            let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);
            // The last row plays and the queue repeats: its first song is
            // prepared as the next one.
            let _ = fx.queue.set_queue(make_songs(&["a", "b"]), Some(1)).await;
            fx.playback
                .set_repeat_mode(crate::types::queue::RepeatMode::Playlist)
                .await;
            let engine = fx.playback.audio_engine();
            engine
                .lock()
                .await
                .store_prepared_decoder(
                    crate::audio::AudioDecoder::default(),
                    "http://127.0.0.1:9/rest/stream?id=a".to_owned(),
                    None,
                    crate::audio::engine::PreparedTransitionDirectives::default(),
                )
                .await;
            assert!(engine.lock().await.is_next_track_prepared().await);

            let x = make_songs(&["x"]);
            match edit {
                "Play Next" => orch.play_next(x).await?,
                "Add to Queue" => orch.enqueue(x).await?,
                _ => orch.insert_at(x, 2).await?,
            }

            assert_eq!(queue_ids(&fx).await, ["a", "b", "x"], "{edit}");
            assert!(
                !engine.lock().await.is_next_track_prepared().await,
                "{edit}: the song prepared before it is gone"
            );
        }
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn play_next_when_no_current_inserts_at_zero() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        // Empty queue → current_index = None → target = 0.
        let _ = fx.queue.set_queue(vec![], None).await;
        orch.play_next(make_songs(&["x", "y"])).await?;

        assert_eq!(queue_ids(&fx).await, vec!["x", "y"]);
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn enqueue_and_play_noop_on_empty_input() -> Result<()> {
        let fx = fixture().await?;
        let orch = QueueOrchestrator::new(&fx.queue, &fx.playback);

        let _ = fx.queue.set_queue(make_songs(&["a", "b"]), Some(0)).await;
        let before = queue_ids(&fx).await;
        orch.enqueue_and_play(vec![]).await?;
        assert_eq!(queue_ids(&fx).await, before);
        Ok(())
    }

    /// Compile-only smoke for the playback-touching verbs (`play`,
    /// `enqueue_and_play` with non-empty input). Both call into
    /// `PlaybackController::play_*` which opens PipeWire output —
    /// behavioral coverage lives downstream once Lane C wires the
    /// real callers and integration tests target a live audio stack.
    async fn _compiles_playback_verbs(orch: &QueueOrchestrator<'_>) -> Result<()> {
        orch.play(vec![], 0).await?;
        orch.enqueue_and_play(vec![Song::test_default("z", "Song z")])
            .await?;
        Ok(())
    }
}
