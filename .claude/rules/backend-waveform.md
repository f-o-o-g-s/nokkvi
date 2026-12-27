---
paths:
  - "data/src/services/waveform/**"
  - "data/src/types/waveform.rs"
  - "src/update/waveform.rs"
  - "src/state/waveform.rs"
---

# Waveform envelopes

Navidrome serves no peaks, so the Waveform seek bar style's envelope is worked out once per song and cached under `~/.cache/nokkvi/waveforms/<server hash>/` (`services/waveform/`, whose module docs explain each choice; `AppService::cached_waveform` / `scan_waveform` / `next_song_id_in_play_order`).

- **A scan requests the EXACT playback stream URL** (`waveform::scan_url` → `StreamSession::stream_url`), so the envelope matches what is heard, and with Navidrome's transcode cache on it reads playback's cache entry instead of starting a second ffmpeg run. A song streamed as a transcode is not scanned, since the scan would download it a second time over the link the Streaming Quality setting spares: the PLAYING song is judged by the stream it opened (`requests_transcode` on the engine's `queue_track_source`, so a switch back to Original never scans the raw file under a transcode), any other song by the setting it will open under (`ScanEnd::SkippedTranscode`, which the UI settles like a failed scan).
- The scan opens the stream with playback's own `AudioDecoder`, told to read it once from front to back (`set_reads_front_to_back` → `FrontToBackReader`, `audio/front_to_back_reader.rs`): 2 MB runs, one request each (`a_scan_downloads_the_song_once_in_long_runs`), where playback's reader costs a round trip per 256 KB. Keep the runs short and the wait for `PlaybackLink`: the whole file in one request starved a hi-res song on a 50 Mbit, 80 ms link (5 s of dropouts), and the speed floor below never saw it, since the scan itself ran fast. A jump away (a chaptered M4A, at every chapter) fetches that piece alone and leaves the run open. The scan caches nothing when it is cancelled (the UI's per-scan `TaskManager::child_token`, which logout's shutdown also fires), when it ends more than max(2 %, 2 s) short (a dropped connection reads as a clean EOF), or when it runs slower than 4x realtime after a 3 s grace, which also turns scanning off for the session so a slow link never trades playback's buffering for a waveform. A failed cache write is logged and the envelope still reaches the bar.
- A cache file is checked against the song's size + duration + suffix (a replaced file rescans), written temp + rename (each writer its own temp name), and pruned LRU-by-mtime past 64 MB once per session.
- The UI side (`update/waveform.rs`, `state::WaveformState`) is level-set from the 100 ms tick: one job at a time, numbered so a late result from a dropped job never clears a newer one; the playing song first (cache, then a scan once 3 s in), then the next song in play order (asked again every `WAVEFORM_NEXT_REFRESH`, since a Play Next or reorder moves it), whose envelope waits in `ready` and shows the moment it starts. A song that left the queue or whose scan failed is given up for that play, so nothing is re-planned every tick.
