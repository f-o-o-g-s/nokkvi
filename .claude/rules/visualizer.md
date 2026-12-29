---
paths:
  - "src/widgets/visualizer/{mod,state}.rs"
  - "data/src/audio/spectrum.rs"
  - "src/visualizer_config.rs"
  - "data/src/types/visualizer_config.rs"
  - "data/src/types/player_settings/visualizer.rs"
  - "data/src/services/settings_tables/visualizer.rs"
  - "src/theme/cover_visualizer.rs"
---

# Visualizer

The GPU side of Bars / Lines / Scope is in `visualizer-shaders.md`, MilkDrop in `visualizer-milkdrop.md`.

## SpectrumEngine (RustFFT)

Pure-Rust dual-band FFT (bass 2×, treble 1×) in `data/src/audio/spectrum.rs`, zero allocation. `max_bars_for_sample_rate()` caps treble bins; `interpolate_bars()` fills gaps. The engine rebuilds on any sample-rate change: `build_spectrum_engine` stops the upper cutoff at half the rate, because a refused build leaves the last track's engine running at the wrong rate.

**Channels.** The decoder never upmixes, so the tap hands over mono as it is, with the channel count on `VisualizerCallback` (more than two channels come mixed to stereo, audio-engine.md); a tap batch is whole frames. `VisualizerState::audio_callback` folds a batch to stereo frames the way the stereo output plays it (mono to both sides), so `sample_buffer` is always L, R and the spectrum engine, the Scope ring and the MilkDrop analyzer read it alike. Count chunks in frames (`chunk_size_for`). The spectrum path takes one chunk a tick plus whatever is past three: the worker ticks a touch under 60 Hz, and every sample must reach the engine because a cut splices the stream and lights bars far from the music. `SpectrumEngine` transforms both channels in one complex FFT (left in `re`, right in `im`; `channel_average` separates them) and averages per band before gain and smoothing; a downmix first would cancel opposite-phase sound.

**Parity with cavacore.** Gain and smoothing follow cavacore.c scaled to the tick rate, pinned by `a_200_hz_sine_matches_the_cavacore_blueprint`. Accuracy comes first: tune an effect that reads the bars, never the spectrum under it.

Smoothing filters are mutually exclusive (`waves_filter` / `monstercat_filter`, `state.rs`): `waves` (Catmull-Rom) or `monstercat` (values below `MONSTERCAT_MIN_EFFECTIVE` snap to off).

**MilkDrop's audio path.** In MilkDrop mode `tick()` skips the spectrum engine and pushes the WHOLE buffered run (no chunk a tick: the analyzer is stateful and a splice reads as an onset) into a `particle_audio::Analyzer`, rebuilt only when the stream rate changes (never on `pending_engine_reinit`, which every settings write sets). It publishes `Features` into `shared.features` with `try_lock`, and the decimated `analysis_sample_rate()` into `shared.analysis_rate`; `apply_features` is a straight field copy.

## Modes

`VisualizationMode` (`data/src/types/player_settings/visualizer.rs`) cycles Off → Bars → Lines → Scope → Milkdrop (player-bar toggle and `v`); the UI enum in `widgets/visualizer/mod.rs` drops Off (`from_setting()`). Mode categories are exhaustive predicates, never a `==` list: `fills_panel()`, `is_stroke()`, `uses_waveform()`. The FFT worker's mode is one `WorkerMode` cell in `VisualizerState`, written only by `Nokkvi::sync_visualizer_mode` (with the feed gate) on a mode change, a settings load and login; the per-frame `.mode()` builder in `view()` never writes it.

**Placement.** Bars and Lines each carry a `VisualizerPlacement` (`OverCover` default / `BottomBand` / `NowPlayingCard`), Scope and MilkDrop a `PictureVisualizerPlacement` (the same without the band). `BottomBand` draws above the player across its x-range, or at the window's bottom with the player along the top (`Nokkvi::bottom_chrome_span`; `bottom_chrome_reserve` is the height under it). `OverCover` draws over the panel cover (Queue, Radios, Theater) in any play state (it freezes when paused); Bars/Lines take `height_percent` of the cover height. `widgets::visualizer::resolve_placement(..) -> VisualizerSlots` is the single source of truth for the render fork (the slots are exclusive: one GPU state draws in one place a frame); `app_view` and `Nokkvi::over_cover_overlays()` call it. The over-cover layer order (cover, lyrics scrim, visualizer, boat, lyric text; under MilkDrop the scrim sits above the visualizer) lives once in `compose_cover_panel` (`base_slot_list_layout.rs`), so a new layer goes there. `NowPlayingCard` draws inside the Now Playing card and falls back to `OverCover` while no card is on screen (ui-cover-card-visualizer.md).

**Mode enums** are `wire_enum!` invocations in `data/src/types/visualizer_config.rs`: explicit per-variant wire literals and `#[repr(u32)]` discriminants; declaration order is the dropdown order (`all_wire_strs()` feeds each row's `ui_meta.options`, and dispatch parses with the tolerant `from_wire_str`; visualizer dropdowns key on wire strings, unlike the `from_label` tabs). Pin tests assert each `ALL` lists every variant once, in order.

## Configuration

- Behavior lives under `[visualizer]` and its `bars` / `lines` / `scope` / `milkdrop` sub-tables in config.toml; colors under `[dark.visualizer]` / `[light.visualizer]` in the theme file.
- **Visualizer From Album Art** (`general.dynamic_visualizer`) swaps the bar and peak gradients for ones built from the playing cover (`theme/cover_visualizer.rs`): read them through `theme::get_visualizer_colors()`, never `get_visualizer_colors_dark()`. Themed MilkDrop presets take the cover's colours through `theme::cover_milkdrop()` only while it is on.

## Configuration pipeline

- Pure types (`VisualizerConfig`, the per-mode configs, the `wire_enum!` enums, `validate()`, `keys::ALL_KEYS`) live in `data/src/types/visualizer_config.rs`; the UI residue (`ThemeBarColors`, `SharedVisualizerConfig`, `ConfigWatcher`) in `src/visualizer_config.rs`.
- Persistence is config.toml `[visualizer]` ONLY, never redb (`persisted_player_settings_json_has_no_visualizer_key`). `SettingsManager` holds it in memory, mirrored wholesale onto `LivePlayerSettings.visualizer`.
- Rows and dispatch come from the `Tab::Visualizer` `define_settings!` table; setters go through `mgr.with_visualizer(..)` (validate rides along). Several f32 fields surface as INT pixel rows: `every_visualizer_macro_row_dispatches` pins row/dispatch type agreement.
- Writes: `handle_visualizer_config_write` dispatches first (a miss or type error writes nothing), then the manager writes `[visualizer]` from memory (`write_visualizer_toml`), then `apply_visualizer_settings` → `push_visualizer_to_shared` (change-gated). It deliberately skips `handle_player_settings_loaded`, which re-applies playback / SFX / engine / column state and would clobber an in-flight async persist (a just-released volume slider). monstercat/waves exclusivity lives in the data-crate setters, and both keys reach the file (`a_visualizer_save_writes_the_exclusive_partner_too`). Restore Defaults is `SettingsManager::reset_visualizer` (memory and file, or neither).

## Runtime

- Hot reload: watcher → `SettingsConfigReloaded` → `reload_from_toml` → `PlayerSettingsLoaded` → shared config apply.
- `is_dirty()` / `clear_dirty()` gate redraws, so the GPU idles when paused. `apply_config()` sets `pending_engine_reinit` for the FFT thread to pick up.
- The FFT tick takes its locks with `try_lock()` only and skips on contention; only the main render thread may use `lock()`. With less than a chunk buffered for `IDLE_AFTER_EMPTY_TICKS` it stops ticking and polls every `IDLE_POLL`, so a paused app costs no 60 Hz worker.
