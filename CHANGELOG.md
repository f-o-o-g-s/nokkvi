# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- Queue Layout, a new Queue toolbar button and Interface setting, can show the queue as a freely scrolling list instead of slots.
- Its Albums layout groups the queue under album headers; click, right-click or drag a header to act on the whole album.
- List and Albums have columns of their own in the columns menu, with a new Artist column you can turn off.
- Albums, Artists, Songs, Genres, Playlists, Radios and Similar can be scrolling lists too, from a new toolbar button or Show as a List in Settings.
- The playlist editor can be a list as well, with its badge under Show as a List.
- In a list, an opened album, artist, genre or playlist stays at the top while you scroll through what's in it.
- Songs as a list puts each album's songs under a header when you sort by Album or Artist.
- Row Height and Spacing, in a list's columns menu, set every list at once: one or two lines a row, from tight to roomy.
- Group Albums, in the sort menu of the Queue's Albums layout, brings each album's scattered songs together without skipping any still to come.
- Card Corners, beside Card Surface, keeps the Now Playing card square in a rounded app, or round in a square one.
- The Now Playing card has a small key for each mode besides Shuffle and Repeat, lit while the mode is on.
- Card Mode Keys sets which of those keys show: All, Only Active for the modes that are on, or None.
- UI Sounds Volume, a Playback setting, sets how loud the app's own sounds are; scrolling over the card's UI Sounds key does too.
- Restore Order, at the end of the Queue's sort menu after a sort, puts the songs back in the order they had before.
- Single View Button, a setting under One Strip, replaces the tabs with one button that shows the current view and opens a menu of views.
- Every visualizer can now play inside the Now Playing card: with one on, right-click the card and pick Now Playing Card under Visualizer Placement.
- Draw Over the Card's Cover puts Bars and Lines over a tall card's cover, or behind its cover and controls; Card Visualizer Height sizes them.
- Docked or in a pane, a wide Now Playing card has three columns: the song, the controls, then the mode keys and volume.
- Docked or in a pane, a Now Playing card with the room shows the song's codec, bitrate and bit-perfect badge, unless a Metadata Strip does.
- Clicking the song's title or artist on the Now Playing card runs your Click Action, as on the strip.
- Gallery, a new built-in layout in Edit Layout, puts the list over the Now Playing card, beside a cover as tall as the window.
- The Now Playing card can be your player everywhere: right-click the player and pick Card under Player Style, or Bar to go back.
- With the card as your player, Theater Mode shows it too, larger on a big screen; Up and Down set the volume there.
- A number in Settings can be typed: click it, or press Enter on its row, type the value and press Enter.

### Changed

- The app menu's button is now the nokkvi longship instead of three lines, and Harbour's icon is a house.
- Harbour is now one of the tabs: drag it anywhere along the top bar or the sidebar.
- A Harbour you dragged to the middle of a Navigation pane now shows there in the top bar and sidebar too, not at their end.
- Tabs shown as icons in the sidebar, a Navigation pane or a top bar without One Strip now name themselves when pointed at.
- Sorting the queue by Album now puts each album's songs in disc and track order.
- With a Now Playing Card pane in your layout, Settings and other full-window views keep the card along the bottom instead of the player bar.
- Docked or in a pane, the Now Playing card is about half as tall in a low window, its controls on one line.
- With Rounded Corners on Player Only, the Now Playing card is square with round controls; Card Corners on Round brings the old look back.
- Shift+Up/Down moves every selected song together, in the queue and the playlist editor.
- Songs you drag together stay selected where you drop them, in the queue and the playlist editor.
- Ctrl+D in the playlist editor removes the selected songs from the playlist you are editing.
- New installs start with every view as a list, the Now Playing card, the Gallery layout and 3D visualizer bars without bloom; your setup stays.
- New installs take the accent and visualizer colors from the album art; Settings → Theme has a switch for each. Your setup stays.
- Picking a theme now says when the album art colors the accent or the visualizer in its place, and so does Browse Themes.
- Editing a theme file while the album art hides the colors you changed now shows a message naming the switch to turn off.
- In Settings, Slot List is now Lists, Row Density's Default is Medium (your choice stays) and Slot Text Links is Clickable Text Links.
- The Player Bar section is now Player, its Player Bar Style is Player Style, and the style called Standard is Bar.
- The Player section lists only the settings your player uses, so the bar's mode buttons are not there while the player is the card.
- The visualizer settings name their choices in words, such as Bottom Band, instead of the way config.toml spells them.
- A few results in the Settings search now sit at the top, instead of spread out over the page.
- In a window under 714 px high, Settings puts its categories along the top at any width, as it does in a narrow window.
- The window opens at 1280x760 instead of 1024x768, on desktops that let it pick its size.

### Fixed

- One click on a switch or a choice in Settings now changes it; the first click only selected its row.
- On some themes and on light Frosted cards, the Now Playing card's seek bar hardly showed the played part; it now stands out.
- With Over the Cover on, the player no longer vanishes where no cover on screen has room for it; it stays docked.
- With the player in a pane along the top of a layout, messages and the Bottom Band visualizer now show at the window's bottom.
- Editing a saved layout in config.toml while a layout rule has it on screen changes the window at once; a divider drag wrote over it.
- Saving a layout, or dragging a divider under a layout rule, no longer deletes saved layouts in config.toml that nokkvi can't read.
- In Theater Mode the player bar and the Mini Player no longer fold mode buttons they have the room for into the ⋮ menu.
- Edit Layout in the player's app menu leaves Theater Mode first; the editor opened behind the cover, out of sight.
- An empty library view, such as Playlists before your first one, no longer says that nothing matches your search.
- With Consume on, Auto-Follow no longer misses the next song now and then.
- With Consume on, Next on the last song takes it out of the list; it stayed there and played as "Not Playing".
- After removing every song from the queue by hand, Play starts what you queue next instead of the removed song.
- After Clear Queue, the highlight starts at the top of what you queue next.
- Songs ticked in the queue stay ticked when the next song starts, so Ctrl+D no longer removes the playing song instead.
- Ctrl+D keeps your place in the queue, so pressing it again removes the next song instead of one further up.
- Letting go of a dragged song back where it was in the queue no longer starts playing it.
- After dragging a song you hadn't selected, Ctrl+D takes that song, not one from an earlier selection.
- Dragging a song in the playlist editor no longer adds one you had pointed at in Songs before.
- In a narrow queue, song times are no longer cut to "4:…" and hearts no longer shrink.
- Pressing Play after the queue has ended shows the song it replays instead of "Not Playing".
- With several panes, tapping one on a touchscreen gives it the keyboard, as a click does.
- With a toolbar menu open, one click on another menu's button opens that one; it took two.
- Play Next on songs that include the playing one leaves it playing and moves the others, instead of showing the wrong song as playing.
- With Consume on, an album played to its end and queued again starts from its first song instead of its last.
- With Consume on, skipping faster than Autoplay can add songs no longer stops the music for good.
- With a visualizer on, views that don't show it, like Albums and Settings, no longer use extra CPU while music plays.
- The compact Now Playing card no longer cuts off the tails of letters like g, p and y in the artist and album line.
- A Now Playing Card pane no longer leaves a wider gap on the sides that face another pane.
- On a touchscreen, a tap now opens the toolbar's menus: columns, the playlist's name and One Strip's ⋮.
- Tab names in the top bar, sidebar, Navigation pane and Settings' narrow category row are no longer cut off; they shrink, then become icons.
- Clicking the lit Settings tab in the sidebar closes Settings, as it does in the top bar.
- In a narrow window, settings no longer lose their last choices or a number's second arrow button; choices wrap and sliders get shorter.
- Song counts in the library picker line up however long they are.
- After you play a result from another view's search, the Queue's search box no longer takes the keyboard, so Space and your other hotkeys work.
- One visualizer value in config.toml that can't be read no longer resets all your other visualizer settings the next time you change one.
- Starting with a value in config.toml that can't be read now says which one, before a changed setting writes over it.
- In light mode with a theme that has no light colors, such as Nord or Dracula, the Tinted Now Playing card's text is readable.
- Escape on an open menu closes the menu alone and the list keeps its place, and / closes the menu instead of searching under it.
- In the Bottom Band, a tall visualizer no longer runs down over the title and seek bar of a Now Playing Card pane.
- Hiding a MilkDrop preset now tells you so even with Show Preset Names on; the next preset's name replaced the message.
- If you build nokkvi yourself, About names the commit you built; after a rebuild it could still show an older one.
- With the built-in font, the song title on the Now Playing card no longer comes out in a different typeface.
- Dragging the scrollbar to the end of Albums, Artists or Songs no longer leaves the covers there grey until you scroll.
- After a start, a smart playlist no longer shows one album's cover now and then instead of its four.
- Ticked rows no longer turn into other rows when you close an opened album or playlist, or start a new Similar or Top Songs search.
- A new sort or search starts at the top even when your server's library changes while it loads.
- Shift+C finds the playing station in a searched Radios list, and the playing genre with another genre open above it.
- Starting nokkvi no longer flashes the Classic layout for a moment before your own appears.
- Resetting Opacity Gradient in Settings now turns it off, the way nokkvi ships it; it turned it on.
- Shuffle, Repeat and the ⋮ on the Now Playing card now say what they are when pointed at, like the player bar's buttons.
- Harbour's header counts the rows you see instead of the songs and albums behind them.
- Typing a number at a row in Settings no longer opens other views, where pressing Enter could replace your queue.
- Dragging the Interface Scale slider no longer runs off to 50% or 200%; the window takes the size you stop at when you let go.
- The seek bar no longer jumps back to the old time for a moment when you let go, even at the song's end.
- Left and right no longer trade places now and then after a seek, a pause or a start.

### Removed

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

## Older releases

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
