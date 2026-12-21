# Changelog — v0.36.x archive

Releases v0.36.0–v0.36.1, covering 2026-12-16. The current changelog (v0.37.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

## v0.36.1 — 2026-12-16

### Fixed

- After a song change, Theater Mode, Now Playing and Browsing Art could keep the new song's blurry thumbnail instead of its full-size cover.
- With Auto-Follow Playing Track off, the Queue's cover could stay a blurry thumbnail after a song change.

## v0.36.0 — 2026-12-16

### Added

- Over the Cover, a new Player Bar setting, takes the player bar out of its dock and shows the controls over a cover on screen.
- By default the controls are a Now Playing card with the song, a seek bar and its times, the transport and the volume.
- The Now Playing card has a heart that stars the playing song.
- The card's ⋯ button opens a menu of every playback mode the card has no button for, such as Consume, Crossfade and the Equalizer.
- With no navigation bar or Navigation pane on screen, the card has a ≡ button for the app menu.
- On a cover under 440 pixels wide the card leaves out the album name.
- On a cover under 440 pixels wide the card's volume is an icon alone.
- The scroll wheel anywhere on the card sets the volume, as on the player bar.
- On a cover under 360 pixels wide, shuffle and repeat move from the card into its ⋯ menu.
- The card fits on covers too narrow for the player bar.
- Over the Cover Style, under Over the Cover in Settings, switches between the Now Playing card and the full player bar.
- Card Surface draws the card in a shade of the playing cover's main color (Tinted, the default) or on the theme's own surface (Theme).
- When a song with another cover starts, the card's color fades in from the theme's surface.
- Over a Browsing Art pane following a library view, the card takes the theme's surface whatever Card Surface says.
- Card Position, under Card Surface in Settings, puts the card along the top of its cover, across its middle, or along the bottom (the default).
- A card in the middle of its cover rises into place from just below it.
- Changing Card Position brings the card up where it now sits.
- Where no cover has room for the card, it waits below the bottom edge whatever Card Position says.
- The card or bar can sit over the Queue's cover or over a Now Playing, Browsing Art, Visualizer or Lyrics pane.
- With Over the Cover on, the card or bar slides over the cover when you point at it or press a playback key.
- By default the card or bar over a cover slides away once the pointer rests on the cover or leaves it.
- Turning off Auto-Hide, under Over the Cover in Settings, keeps the card or bar up over its cover, even in a background window.
- With Auto-Hide off, a card or bar waiting below the bottom edge still slides away.
- A song that starts by itself brings the card up.
- Pressing on the card keeps it up until you let go.
- Where no cover on screen has room, the card or bar waits below the bottom edge and comes up when you point there.
- Over a Browsing Art pane following a library view, the bar, and a card set to Bottom, come down from the top edge.
- A Standard bar over a cover shows the metadata strip above its controls unless a Metadata Strip pane or the top bar does.
- A Player Bar pane gives its room to its neighbours while the card or bar is over a cover.
- Where the card or bar would cover the Theater Mode icon, the icon rides above it and hides while it's down.
- The player bar's right-click menu has a row to turn Over the Cover on or off.
- The cover the card or bar sits on, or would sit on, lists the same row in its right-click menu.
- With Over the Cover on, both menus also list Over the Cover Style and Auto-Hide.
- Right-clicking the Now Playing card opens its own menu, with Over the Cover, its style, Card Surface, Card Position, Auto-Hide and the seek bar style.
- At the top of its cover, the card's ⋯ menu opens below the button.
- The card menu's Reset to Defaults resets only what that menu lists, Over the Cover included.
- Right-clicking the song's title or artist on the card opens the song's menu, as on the metadata strip.
- `nokkvi status` reports where the player bar is: docked, over a cover, or at the bottom edge.
- Extend Cover Edges, on by default, stretches a cover's outer edges across the empty space beside it at Native Shape, fading into the background.
- Extend Cover Edges works in the Now Playing and Browsing Art panes and in Theater Mode.
- Turning off Extend Cover Edges, under Cover Pane Fit in Settings, leaves the plain background beside the cover.
- At Native Shape, the cover's right-click menu and Theater Mode's list Extend Cover Edges after Cover Fit.

### Changed

- Holding a key acts once, except list movement, seeking, rating, zoom, moving a track and the Settings arrows, which keep repeating.
- Keys in config.toml that nokkvi doesn't know, such as a newer version's settings, stay there when it saves.
- A search left in a large queue no longer slows the window while a visualizer or timed lyrics play.
- Changes to a large queue, such as a Play All filling it page by page or a track ending, take less CPU.
- The queue is saved at most once a second, instead of rewritten whole for every page a Play All adds, every scrobble and every rating.
- Playing or adding an artist asks the server for its songs in batches of albums instead of one album at a time.
- A selection of albums, artists, genres or playlists, or a Trawl mix, loads four items at a time instead of one by one.
- Genres and Playlists show each row's cover grid as soon as it is found, rows on screen first, not after the last one.
- Searching or reloading Genres and Playlists no longer asks the server again for every row's cover grid.
- LED Segment Height is a percentage of the bar height, so LED bars keep their look when the window is resized or fullscreened.
- A custom LED Segment Height set in pixels goes back to the 2% default.

### Fixed

- The player bar menu's Reset to Defaults moves every mode button back onto the bar, even with Show Active Mode Buttons also changed.
- From the Mini Player, the player bar menu's Reset to Defaults also resets the Standard bar's seek bar style.
- A right-click menu taller than the window fits inside it and scrolls.
- In Theater Mode, the seek bar's time tooltip shows when the bar slides up under a pointer that isn't moving.
- Restore Defaults on the Visualizer tab resets the bars, lines, scope and MilkDrop settings too, not only the general ones.
- A saved queue nokkvi can't read is kept in `app.redb` and a message says so, instead of an empty queue being saved over it.
- One saved setting nokkvi doesn't recognize no longer resets the volume and the default playlist.
- Shuffle, Repeat or Consume changed from a script or desktop widget on the login screen no longer leaves their buttons stuck after logging in.
- `nokkvi love` and `nokkvi rate` report an error while logged out instead of claiming they worked.
- The sort keys (Shift+Left and Shift+Right) no longer re-sort the queue while a tab of the library browser beside it has the keyboard.
- Shift+C centers the playing song in the focused library browser tab instead of the queue, and keeps ticked rows when it isn't listed.
- Get Info, Find Similar and other single-song menu entries in Songs no longer clear the rows you ticked.
- Clicking an artist, album or genre in the playlist editor selects the row instead of opening Get Info for the first song.
- Albums with more than 500 tracks, such as Navidrome's [Unknown Album], open, play and queue in full.
- A redirect from Last.fm or ListenBrainz can no longer send your radio scrobbling session key to another host.
- Under Append & Play, Enter on a track under an album or playlist adds that track and plays it instead of replacing the queue.
- Under Append & Play, Enter on an album under an artist or genre adds that album and starts it.
- Under Append & Play, Enter on ticked rows or an artist's release-type header adds them and plays the first.
- Under Append & Play, Enter on a Harbour item, shelf or Random pick adds it and plays it.
- An Append & Play that fails while a station plays gives the station's controls back, as a failed Play All does.
- Find Similar (Shift+S) while a station plays says it isn't available instead of finding songs like the last queue song.
- Top Songs (Shift+T) while a station plays opens the top songs of the artist the stream names, instead of saying there is none.
- Copy Track Info on a station copies the stream's artist and title, or the station's name, instead of a dash and the name.
- `nokkvi status` on a station reports the stream's title and artist, as MPRIS does, instead of the station's name and a blank artist.
- `nokkvi status` names the playing station in a new `station` field.
- Shift+C in the queue centers the row that plays when its song is queued twice, not the first copy.
- Shift+C in Radios centers the playing station when the queue is empty, instead of saying nothing is playing.
- Shift+C in Albums, Artists, Genres or Songs while a station plays leaves the list alone instead of jumping to the last queue song.
- Shift+C in Artists finds the playing song's artist when the song credits several artists, without reloading the list from the top.
- Shift+C in Artists tells two artists with the same name apart.
- Every `nokkvi` command that needs a signed-in session reports an error on the login screen instead of claiming it worked.
- Media controls from a desktop widget or the tray do nothing on the login screen, where they showed "Queue is empty" or moved the volume.
- Holding Space or Shift+L acts once instead of flipping play and pause, or the star, back and forth until you let go.
- After Stop, the Play button, `nokkvi play` and MPRIS Play start the stopped song again instead of the highlighted queue row.
- Before anything has played, Space, the tray and `nokkvi play-pause` start the highlighted queue row, as the Play button does.
- Play after stopping a station starts the station again, instead of a queue song under the station's name.
- Space after stopping a station with an empty queue starts the station again instead of saying the queue is empty.
- Reset to Default on Row Density, Merged Mode and Suppress Library Refresh Toasts gives the value a fresh install starts with.
- The login screen at launch draws your rounded corners, row density and the rest of your look instead of square corners.
- Saving a setting keeps your comments in config.toml's `[settings]`, `[hotkeys]` and `[views]` sections.
- Turning Verbose Config on keeps your comments and old color palettes in config.toml's `[visualizer]` section.
- A track under a playlist offers Find Similar, Top Songs and Show in File Manager, like the same song under an album.
- Show in File Manager on a Similar or Top Songs result opens the song's real folder, not one guessed from its album artist and album.
- A pinned pane that a settings change gives room to, such as dropping the top bar, loads its list instead of staying empty.
- Opening the layout editor in a window too small for the panes loads the pinned views it shows.
- Opening the library browser over a narrow queue pane fetches the playing song's lyrics and full-size cover.
- Playing or adding an artist reports an error when the server fails one of its albums, instead of silently leaving that album out.
- Playing an artist with two albums of the same name plays each album through instead of alternating their tracks.
- An output chosen for nokkvi in pavucontrol stays after a restart or a bit-perfect rate change instead of falling back to the default.
- Mixers such as pavucontrol list nokkvi by name with its icon, instead of only the playing song's title.
- Settings rows with half-percent steps, such as Scope's Line Thickness, show 1.5% instead of rounding to a whole percent.
