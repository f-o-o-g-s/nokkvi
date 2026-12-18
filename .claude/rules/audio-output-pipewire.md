---
paths:
  - "data/src/audio/{renderer,rodio_output,pipewire_output,music_bridge,sfx_engine,sfx_synth}.rs"
---

# Audio Output: PipeWire

Volume, fades and bit-perfect: `audio-output.md`; normalization and ReplayGain: `audio-output-gain.md`.

## Audio Output (native PipeWire)

One native PipeWire stream via a shared `rodio::Mixer`:
- The renderer owns the music sink (`AudioRenderer::music_sink`, an `ActiveSink`: native PipeWire or the cpal fallback) and rebuilds it at the track's native rate in bit-perfect mode; SFX voices and the volume/title mirror reach it through `MusicOutputBridge`
- **UI sounds are synthesized, not shipped**: `SfxEngine::new` renders each `SfxType` from its recipe in `sfx_synth.rs` (std-only DSP, fixed-seed noise, so every launch sounds the same; ~12 ms for all six in release). A WAV in `~/.config/nokkvi/sfx/` under the sound's `override_filename()` replaces it. Nothing seeds that dir any more (seeded copies used to shadow every later change to the built-ins); `prepare_sfx_dir` writes a `README.txt` and deletes only files byte-identical to the retired stock set (`RETIRED_STOCK_FILES`: length + MD5, never the bytes, whose source was never established). Tune a sound by editing its recipe; `wav_bytes` (test-only) encodes a render for listening
- `NativePipeWireSink` runs a dedicated `pw_nokkvi_out` thread with its own PipeWire mainloop
- **Nokkvi owns the node's volume**: on the PipeWire-native path (`pw_volume_active`, audio-output.md) SfxEngine sends cubic (`v³`) to PipeWire over IPC. `MusicOutputBridge::publish` re-sends the user's level to every new node, and two things used to lose it, each enough to play a rebuilt node at 100% under the slider until the slider moved (every bit-perfect sample-rate rebuild, and the first track at launch). (1) PipeWire drops a `set_control` sent before the stream has negotiated its format (the control is unknown yet; the call still returns 0), and the re-send comes right after connect: the `pw_nokkvi_out` thread keeps the last asked-for level (`wanted_volume`) and applies it again on the stream's `Format` param and on entering Paused/Streaming (`set_channel_volumes`). (2) WirePlumber's stream-restore runs asynchronously after the node appears and put its saved or 100% default level on top: the stream sets `state.restore-props = false` (`stream_properties`). Tests `stream_opts_out_of_wireplumber_volume_restore` and the ignored live `a_volume_sent_as_the_stream_connects_reaches_the_node` (`-- --ignored`, needs a PipeWire session)
- **The node names the app itself**: `stream_properties` puts `application.id` / `.name` / `.icon-name` (`org.nokkvi.nokkvi`, the `.desktop` id and installed icon) and `node.name` on the NODE, as `pw-play` does. libpipewire copies none of the context's properties onto a stream node (it only derives `node.name` from them), and WirePlumber files a stream's saved state under the first of `application.id`, `application.name`, `media.name`, `node.name` the node carries; named only on the context, nokkvi was filed under the per-track `media.name`, so an output picked in pavucontrol was saved under one song and never restored. `media.name` stays the playing title (mixers show it under the app); `node.name` stays `Nokkvi`, which `probe_sink_holder` matches. Test `stream_names_the_app_on_the_node`
- Each track gets an `ActiveStream`: `RING_BUFFER_CAPACITY = 5_000_000` samples (~52 s at 48 kHz stereo, sized for radio jitter) + a `StreamingSource` (a pull-model `rodio::Source`: the PipeWire callback pulls f32 samples) added to the mixer
