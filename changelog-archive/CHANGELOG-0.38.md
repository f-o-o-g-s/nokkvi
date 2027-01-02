# Changelog — v0.38.x archive

Releases v0.38.0 through v0.38.1, from 2026-12-26 to 2026-12-27. The current changelog (v0.39.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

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
