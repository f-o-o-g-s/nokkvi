# Changelog — v0.37.x archive

Release v0.37.0, from 2026-12-21. The current changelog (v0.38.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

## v0.37.0 — 2026-12-21

### Added

- One Strip, a new Interface setting on by default, puts the top tabs and the Compact toolbar of the list under them on one line.
- In a narrow window One Strip shows the tabs as icons, and toolbar buttons that don't fit go into a ⋮ menu.
- Where there's room, the Now Playing card has rating stars beside its heart to rate the playing song; Rating Stars in Settings turns them off.
- The Now Playing card shows a small sharp copy of the playing cover next to the song and its controls, where there's room.
- Card Surface has a third choice, Frosted: the playing cover blurred behind the Now Playing card.
- A new Now Playing Card panel puts the card in a pane of its own, in place of the player bar.
- Skip Low-Rated Songs, under Playback in Settings, lets Autoplay and Instant Mix leave out songs rated up to 2 or 3 stars, not just 1.
- With a Navigation pane on screen, the library picker sits at the end of the main list's toolbar.

### Changed

- Compact is now the default Toolbar Style; Full is still in Settings.
- The current tab is now a slightly raised tab with a thin accent line, in place of the solid accent block.
- On the Queue's Compact toolbar, the playing playlist's name opens a menu with save, edit and server sync, in place of their buttons.

### Fixed

- A song queued twice now shows a new rating, heart or play count on both copies.
- A search that matches nothing now counts 0 of the total, not the whole list.
