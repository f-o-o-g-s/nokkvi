# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- In Theater Mode, a song's lyrics now stand beside its cover, over a slow light in the cover's colors. MilkDrop fills the window behind both.
- Theater Lyrics, in Settings and on Theater Mode's right-click menu, puts the lyrics back on the cover.
- History (key 9) lists every play your Navidrome (0.64 or newer) logged, live. Search it or jump to a day in a calendar.
- Show Plays, in a song's right-click menu, opens History with that song's plays alone. Beside its list you see when you first played it.
- In History's columns menu, Albums Played in a Row shows an album you played through as one row that opens.
- With a ListenBrainz token set, History and Stats can show ListenBrainz's numbers instead; History then goes back to your very first play.
- Stats (key 0) shows what your plays add up to by week, month, year or days you pick, with a chart and your most played.
- Your Year, a button in Stats, shows a year of listening page by page over the whole window and saves it as a picture.
- Stats also shows how long you really listened and what you skip, from a record kept on your PC (Keep Listening Time, in Settings).

### Changed

### Fixed

- Seeking back in the last second of most m4a songs (all but fragmented ones) no longer goes silent and stops playback.
- Dragging a paused song to its end and back no longer lands in the next song.
- When a clicked song fails to start and you play it after all, Previous comes back to it instead of skipping past it.
- FLAC, WAV and ALAC songs with more than two channels (5.1, say) now play them all, mixed to stereo, not just the front two.
- A station that changes format mid-stream (Ogg) or after a reconnect (any) no longer plays at the wrong speed or with swapped channels.
- A radio station that goes away and doesn't come back no longer shows as playing: after about 45 seconds nokkvi says so and stops.
- A radio station you pause in its first seconds, or while it reconnects, stays paused instead of starting to play by itself.
- A click to the left or right of a picker or of Trawl closes it, as a click above or below already did.
- When the saved queue can't be read and starts empty, the Queue no longer names the playlist it was playing from.
- Importing a smart playlist, Create new without a name no longer takes the Update button away.
- In Settings, a click on the title bar or the edge of the font or theme picker no longer closes it.
- Dragging a row takes the one under the pointer, also right after the wheel scrolled the list (in the slot look).
- Resizing the window or switching views no longer clears the rows you picked in Genres and Playlists.
- Genres keep their rows and your place when the server announces a change, instead of showing "Loading..." and jumping to the top.
- `nokkvi switch-account` opens a window closed to the tray when the account needs its password.
- Covers still loading at a logout or account switch no longer end up in the next session.
- A config.toml that doesn't parse is reported at launch with the line of the mistake.
- Fixing a config.toml that was broken at launch no longer loses your lines when nokkvi saves a setting at the same moment.
- A right-click beside the cover opens the menu too: in Theater Mode, in the views' artwork, and in the Now Playing and Browsing Art panes.
- A click on a right-click menu's title or divider, and scrolling over any open menu, no longer reach what is under the menu.
- The smart playlist editor no longer says a library is gone when it is only switched off in the library picker.
- Remove from Playlist takes out the song you clicked, also in a playlist that holds a song whose file is missing.
- The smart playlist editor catches more rules the server can't use, such as an empty date, and no longer warns about ones that work.
- With Navidrome 0.66, smart playlist rules can use a range on genres, tags and roles.
- Importing a smart playlist, picking a default playlist and naming a new one go by all your playlists, not just the ones a search shows.
- Saving a large queue as a playlist, or pushing it to the server, waits until all its songs have loaded.
- When a large queue stops loading partway, Nokkvi says how many songs came in.
- With every library checked in the library picker, a click unchecks that one instead of leaving only it on.
- A broken message from another program can no longer cut Nokkvi off from media keys and the tray or use up gigabytes of memory (RUSTSEC-2026-0740).

### Removed

## v0.38.1 — 2026-12-27

### Added

- With Quick Add to Playlist on, right-click menus offer both: your default playlist by name in one click, and Add to Playlist… to pick another.

### Fixed

- Create Playlist from All Found, on the Similar and Top Songs tabs, no longer adds to the default playlist when Quick Add is on.
- Renaming a private playlist can no longer make it public.
- Dialogs that ask for a name take the keyboard when they open, so typing no longer goes to the search behind them.
- A default playlist that was renamed no longer keeps its old name in Nokkvi once your playlists load.
- Enter on an empty playlist or station name no longer breaks the dialog, which in Add to Playlist could overwrite a playlist with the queue.
- Harbour and Get Info no longer say "0 months ago" for something 30 days old.
- A short network pause can no longer leave a radio station garbled, with its song titles stuck.
- Editing a radio station no longer erases its home page on the server.
- The Waveform seek bar draws several times sooner for a new song on a remote server, and uses about half the data to do it.
- A malformed message from another program can no longer cut Nokkvi off from media keys, the tray icon and notifications (RUSTSEC-2026-0724).

## v0.38.0 — 2026-12-26

### Added

- Library views, the queue and the playlist editor can be freely scrolling lists instead of slots: Show as a List and Queue Layout in Settings.
- The queue's Albums layout groups songs under album headers; click, right-click or drag a header to act on the whole album.
- Row Height and Spacing, in a list's columns menu, set every list at once: one or two lines a row, from tight to roomy.
- Restore Order, at the end of the Queue's sort menu after a sort, puts the songs back in the order they had before.
- Group Albums, in the sort menu of the Queue's Albums layout, brings each album's scattered songs together.
- The Now Playing card can be your player everywhere: right-click the player and pick Card under Player Style, or Bar to go back.
- With the card as your player, Theater Mode shows it too, larger on a big screen.
- The Now Playing card has small keys for EQ, Lyrics and the other modes; Card Mode Keys shows all, only the active ones or none.
- Every visualizer can play inside the Now Playing card: right-click the card with one on and look under Visualizer Placement.
- Docked or in a pane, a Now Playing card with the room shows the song's codec, bitrate and bit-perfect badge, unless a Metadata Strip does.
- Card Corners keeps the Now Playing card square in a rounded app, or round in a square one.
- Gallery, a new built-in layout, puts the list over the Now Playing card, beside a cover as tall as the window.
- Single View Button, a setting under One Strip, replaces the tabs with one button that opens a menu of views.
- UI Sounds Volume, a Playback setting, sets how loud the app's own sounds are.
- A number in Settings can be typed: click it, type the value and press Enter.

### Changed

- New installs start with lists, the Now Playing card, the Gallery layout and colors from the album art; updating keeps the ones you have.
- The app menu's button is now the nokkvi longship, and Harbour is a tab with a house icon that you can drag like the others.
- With Rounded Corners on Player Only, the Now Playing card is now square; Card Corners on Round brings the old look back.
- Sorting the queue by Album now puts each album's songs in disc and track order.
- Shift+Up/Down in the queue and the playlist editor moves every selected song together, and songs you drag together stay selected.
- Ctrl+D in the playlist editor removes the selected songs from the playlist you are editing.
- The window opens at 1280x760 instead of 1024x768, on desktops that let it pick its size.
- In Settings, Slot List is now Lists, Player Bar is now Player, and visualizer choices have plain names such as Bottom Band.

### Fixed

- The seek bar no longer jumps back to the old time for a moment when you let go, even at the song's end.
- Left and right no longer trade places now and then after a seek, a pause or a start.
- Dragging the Interface Scale slider no longer runs off to 50% or 200%; the window takes the size you stop at.
- One click on a switch or a choice in Settings changes it; the first click only selected its row.
- With Consume on, skipping faster than Autoplay can add songs no longer stops the music for good.
- With Consume on, Next clears the last song from the queue, and an album queued again after it played out starts from its first song.
- Pressing Play after the queue has ended shows the song it replays instead of "Not Playing".
- Play Next on songs that include the playing one leaves it playing instead of showing the wrong song.
- Songs ticked in the queue stay ticked when the next song starts, so Ctrl+D no longer removes the playing song instead.
- Letting go of a dragged song back where it was in the queue no longer starts playing it.
- With a visualizer on, views that don't show it, like Albums and Settings, no longer use extra CPU while music plays.
- In a narrow window, tab names, the Queue's song times, Trawl's buttons and choices in Settings are no longer cut off.
- With Over the Cover on, the player no longer vanishes where no cover on screen has room for it.
- On themes like Dracula, the Now Playing card's seek bar shows how far the song is, and Tinted's text is readable in light mode.
- One visualizer value in config.toml that nokkvi can't read no longer resets the others, and a saved layout it can't read isn't deleted.
- With a toolbar menu open, one click opens another menu, and Escape closes the menu without moving the list.
- On a touchscreen, a tap opens the toolbar's menus and gives the pane you tap the keyboard.
- After you play a result from another view's search, Space and your other hotkeys work again in the Queue.
- Dragging the scrollbar to the end of Albums, Artists or Songs no longer leaves the covers there grey until you scroll.

## Older releases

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
