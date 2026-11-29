# Changelog — v0.32.x archive

Releases v0.32.0–v0.32.1, covering 2026-11-22 → 2026-11-23. The current changelog (v0.33.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

## v0.32.1 — 2026-11-23

### Changed

- With Rounded Corners on, list rows are rounded cards with a small gap between them, in the Queue, library views, Harbour and the playlist editor.

## v0.32.0 — 2026-11-22

### Added

- Hotkeys can use Super: press it while rebinding in Settings → Hotkeys, or write `Super + J` in config.toml.
- Settings → Playback → Discord Status shows what you're listening to on your Discord profile, in the Discord app or Vesktop / Equibop.
- The Discord status shows the album cover when your Navidrome is reachable from the internet, else nokkvi's icon.
- With a server reachable from the internet, the cover's link shows your server's address to anyone who can see your Discord status.
- Discord App ID, in the same section, shows the status under your own Discord application's name and icon instead of nokkvi's.

### Changed

- On French AZERTY, the 6 key switches to Playlists instead of lowering the rating.
- On French AZERTY, numpad minus still lowers the rating.
- Hotkeys you rebound on AZERTY, Czech or a non-Latin layout may sit on a different key: check them in Settings → Hotkeys.

### Fixed

- nokkvi builds on Rust 1.95, the oldest version it supports.
- With Accent From Album Art on, a black, white or grey cover keeps the active lyric line on the theme's accent in every shipped theme.
- With the visualizer off, seeking while paused moves the lyrics to the new line instead of waiting until playback resumes.
- When its config and state folders are the same folder, nokkvi keeps its log file instead of deleting it at every launch.
- A Super chord no hotkey uses no longer fires the plain key's hotkey: Super+X used to toggle Random.
- Letter hotkeys work on non-Latin keyboard layouts such as Russian, Greek, Hebrew, Arabic or Thai: each key fires its US position's hotkey.
- On French AZERTY, Czech and other layouts whose number row types symbols, the number keys switch views.
- With Bit-Perfect Output on, a song at a different sample rate plays at your volume instead of full volume.
- When a radio station sends an empty track title, desktop media controls show the station's name instead of a blank title.
- While a radio station plays, desktop media controls and `nokkvi status` no longer report the length of the queue's current song.
- Opening a link or folder no longer leaves a defunct `xdg-open` process behind until nokkvi quits.
