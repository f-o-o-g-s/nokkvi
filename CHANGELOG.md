# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

### Changed

### Fixed

### Removed

## v0.39.0 — 2027-01-02

### Added

- In Theater Mode, a song's lyrics now stand beside its cover, over a slow light in the cover's colors. MilkDrop fills the window behind both.
- Theater Lyrics, in Settings and on Theater Mode's right-click menu, puts the lyrics back on the cover.
- History (key 9) lists every play your Navidrome (0.64 or newer) logged, live. Search it or jump to a day in a calendar.
- Show Plays, in a song's right-click menu, opens History with that song's plays alone, with its count and first logged play beside the list.
- In History's columns menu, Albums Played in a Row shows an album you played through as one row that opens.
- With a ListenBrainz token set, History and Stats can show what ListenBrainz has instead; History then goes back to your first listen there.
- Stats (key 0) adds up your plays by week, month, year, all time or days you pick, with a chart and your most played.
- Your Year, a button in Stats, shows a year of listening page by page over the whole window and saves it as a picture.
- Stats also shows how long you really listened in nokkvi and what you skip, from a record on your PC (Keep Listening Time in Settings).

### Fixed

- Remove from Playlist takes out the song you clicked, also in a playlist that holds a song whose file is missing.
- Saving a queue as a playlist or pushing it to the server while it still loads asks you to wait instead of leaving songs out.
- Seeking back in the last second of most m4a songs (all but fragmented ones) plays on from there instead of cutting the song off.
- 5.1 and other surround songs in FLAC, WAV or ALAC now play their center and surrounds too, mixed to stereo, not just the front two.
- A station that changes format mid-stream (Ogg) or after a reconnect (any) no longer plays at the wrong speed or with swapped channels.
- A radio station that goes away for good no longer shows as playing: after five tries (45 seconds or more) nokkvi says so and stops.
- A radio station you pause in its first seconds, or while it reconnects, stays paused instead of starting to play by itself.
- Dragging a row takes the one under the pointer, also right after the wheel scrolled the list (in the slot look).
- In the slot look, Genres keep their place when the server announces a change, and picked Genres and Playlists rows survive resizes and view switches.
- With every library checked in the library picker, a click unchecks that one instead of leaving only it on.
- The smart playlist editor catches more rules the server can't use, such as an empty date, and no longer warns about ones that work.
- With Navidrome 0.66 or newer, smart playlist rules can use a range on genres, tags and roles.
- A right-click beside the cover opens the menu too: in Theater Mode, in the views' artwork, and in the Now Playing and Browsing Art panes.
- Clicking a right-click menu's title or divider, or scrolling over an open menu, no longer reaches what is under it.
- When config.toml doesn't parse, nokkvi says so at launch and names the line of the mistake.
- A broken message from another program can no longer cut Nokkvi off from media keys and the tray or use up gigabytes of memory (RUSTSEC-2026-0740).

## Older releases

- **v0.38.x** (2026-12-26 → 2026-12-27, v0.38.0–v0.38.1): [CHANGELOG-0.38.md](./changelog-archive/CHANGELOG-0.38.md)
- **v0.37.x** (2026-12-21, v0.37.0): [CHANGELOG-0.37.md](./changelog-archive/CHANGELOG-0.37.md)
- **v0.36.x** (2026-12-16, v0.36.0–v0.36.1): [CHANGELOG-0.36.md](./changelog-archive/CHANGELOG-0.36.md)
- **v0.35.x** (2026-12-08 → 2026-12-12, v0.35.0–v0.35.1): [CHANGELOG-0.35.md](./changelog-archive/CHANGELOG-0.35.md)
- **v0.34.x** (2026-12-05 → 2026-12-06, v0.34.0–v0.34.1): [CHANGELOG-0.34.md](./changelog-archive/CHANGELOG-0.34.md)
- **v0.33.x** (2026-11-28 → 2026-11-30, v0.33.0–v0.33.1): [CHANGELOG-0.33.md](./changelog-archive/CHANGELOG-0.33.md)
- **v0.32.x** (2026-11-22 → 2026-11-23, v0.32.0–v0.32.1): [CHANGELOG-0.32.md](./changelog-archive/CHANGELOG-0.32.md)
- **v0.31.x** (2026-11-18, v0.31.0): [CHANGELOG-0.31.md](./changelog-archive/CHANGELOG-0.31.md)
- **v0.30.x** (2026-11-12 → 2026-11-13, v0.30.0–v0.30.1): [CHANGELOG-0.30.md](./changelog-archive/CHANGELOG-0.30.md)
- **v0.29.x** (2026-11-10, v0.29.0): [CHANGELOG-0.29.md](./changelog-archive/CHANGELOG-0.29.md)
- **v0.28.x** (2026-10-22 → 2026-11-03, v0.28.0–v0.28.2): [CHANGELOG-0.28.md](./changelog-archive/CHANGELOG-0.28.md)
- **v0.27.x** (2026-10-17 → 2026-10-20, v0.27.0–v0.27.2): [CHANGELOG-0.27.md](./changelog-archive/CHANGELOG-0.27.md)
- **v0.26.x** (2026-10-14 → 2026-10-15, v0.26.0–v0.26.1): [CHANGELOG-0.26.md](./changelog-archive/CHANGELOG-0.26.md)
- **v0.25.x** (2026-10-12, v0.25.0): [CHANGELOG-0.25.md](./changelog-archive/CHANGELOG-0.25.md)
- **v0.24.x** (2026-10-11 → 2026-10-12, v0.24.0–v0.24.1): [CHANGELOG-0.24.md](./changelog-archive/CHANGELOG-0.24.md)
- **v0.23.x** (2026-10-09, v0.23.0): [CHANGELOG-0.23.md](./changelog-archive/CHANGELOG-0.23.md)
- **v0.22.x** (2026-10-04 → 2026-10-07, v0.22.0–v0.22.2): [CHANGELOG-0.22.md](./changelog-archive/CHANGELOG-0.22.md)
- **v0.21.x** (2026-09-25 → 2026-10-02, v0.21.0–v0.21.2): [CHANGELOG-0.21.md](./changelog-archive/CHANGELOG-0.21.md)
- **v0.20.x** (2026-09-23, v0.20.0): [CHANGELOG-0.20.md](./changelog-archive/CHANGELOG-0.20.md)
- **v0.19.x** (2026-09-20 → 2026-09-21, v0.19.0–v0.19.1): [CHANGELOG-0.19.md](./changelog-archive/CHANGELOG-0.19.md)
- **v0.18.x** (2026-07-19 → 2026-07-25, v0.18.0–v0.18.4): [CHANGELOG-0.18.md](./changelog-archive/CHANGELOG-0.18.md)
- **v0.17.x** (2026-07-18, v0.17.0): [CHANGELOG-0.17.md](./changelog-archive/CHANGELOG-0.17.md)
- **v0.16.x** (2026-07-15, v0.16.0): [CHANGELOG-0.16.md](./changelog-archive/CHANGELOG-0.16.md)
- **v0.15.x** (2026-07-09 → 2026-07-11, v0.15.0–v0.15.1): [CHANGELOG-0.15.md](./changelog-archive/CHANGELOG-0.15.md)
- **v0.14.x** (2026-07-04 → 2026-07-06, v0.14.0–v0.14.2): [CHANGELOG-0.14.md](./changelog-archive/CHANGELOG-0.14.md)
- **v0.13.x** (2026-07-03, v0.13.0): [CHANGELOG-0.13.md](./changelog-archive/CHANGELOG-0.13.md)
- **v0.12.x** (2026-06-28 → 2026-07-02, v0.12.0–v0.12.2): [CHANGELOG-0.12.md](./changelog-archive/CHANGELOG-0.12.md)
- **v0.11.x** (2026-06-22 → 2026-06-25, v0.11.0–v0.11.3): [CHANGELOG-0.11.md](./changelog-archive/CHANGELOG-0.11.md)
- **v0.10.x** (2026-06-19 → 2026-06-21, v0.10.0–v0.10.1): [CHANGELOG-0.10.md](./changelog-archive/CHANGELOG-0.10.md)
- **v0.9.x** (2026-06-15 → 2026-06-18, v0.9.0–v0.9.4): [CHANGELOG-0.9.md](./changelog-archive/CHANGELOG-0.9.md)
- **v0.8.x** (2026-06-14, v0.8.0): [CHANGELOG-0.8.md](./changelog-archive/CHANGELOG-0.8.md)
- **v0.7.x** (2026-06-07 → 2026-06-10, v0.7.0–v0.7.2): [CHANGELOG-0.7.md](./changelog-archive/CHANGELOG-0.7.md)
- **v0.6.x** (2026-05-25 → 2026-06-06, v0.6.0–v0.6.10): [CHANGELOG-0.6.md](./changelog-archive/CHANGELOG-0.6.md)
- **v0.5.x** (2026-05-21 → 2026-05-24, v0.5.0–v0.5.3): [CHANGELOG-0.5.md](./changelog-archive/CHANGELOG-0.5.md)
- **v0.4.x** (2026-05-16 → 2026-05-19, v0.4.0–v0.4.2): [CHANGELOG-0.4.md](./changelog-archive/CHANGELOG-0.4.md)
- **v0.3.x** (2026-04-27 → 2026-05-14, v0.3.1–v0.3.17): [CHANGELOG-0.3.md](./changelog-archive/CHANGELOG-0.3.md)
