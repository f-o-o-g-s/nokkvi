# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- Private Mode in the app menu stops reporting what you play: no play counts, scrobbles, now playing, Discord status or rating reminders.
- Private Mode is off at every launch.
- A song heard in Private Mode stays unreported to its end, even after you turn it off.
- Turning Private Mode on takes the current song off Navidrome's now-playing list (Navidrome 0.62 or newer).
- Ctrl+P, the tray menu and `nokkvi private` toggle Private Mode.
- `nokkvi status` reports whether Private Mode is on as `private`.
- The app menu's button shows a hat and glasses while Private Mode is on.
- Settings → Playback → Song Change Notification shows a desktop notification with the cover when a new song plays, off by default.
- Set to When Unfocused, the song change notification stays silent while nokkvi's window has the focus.
- Skipping through songs shows one song change notification, for the song you end on.
- On a radio station, the song change notification follows the titles the stream sends and names the station under them.
- Song change notifications are marked transient, which keeps them out of the history of desktops that honour it.
- Private Mode shows no song change notifications.
- `nokkvi now-playing` shows what's playing as a desktop notification, with every notification setting off and in Private Mode too.
- Instant Mix in the right-click menus builds up to 50 songs like the row, replaces the queue with them and plays.
- Song, album, artist, genre and playlist rows, an artist's section headers, Similar results, queue rows and the now-playing strip all offer Instant Mix.
- Instant Mix on one song plays that song first, then the songs like it.
- Instant Mix on the song that is playing keeps it playing and replaces the rest of the queue.
- Instant Mix on a paused song resumes it where it was, with the mix queued behind it.
- An Instant Mix that gets no answer from the server within a minute is given up.
- Instant Mix on a multi-selection builds one mix like up to five of the selected rows.
- Album rows offer Find Similar in their right-click menu.
- Ctrl+M plays an Instant Mix like the focused row, or like the ticked rows as one mix.
- `nokkvi instant-mix` plays an Instant Mix like the focused row from the command line.
- Edit Layout in the app menu splits the window into panes, each showing a view or a panel of your choice.
- The main view keeps following the nav tabs, while a view pinned to a pane of its own stays on screen.
- Queue, Albums, Artists, Songs, Genres, Playlists, Radios and Harbour can each be pinned to a pane.
- A Now Playing panel shows the playing cover, the over-cover visualizer and the lyrics in a pane.
- The layout editor offers six built-in layouts: Classic, Queue Sidebar, Now Playing Sidebar, Stack, Three Columns and Browser.
- In the layout editor, a pane's title bar splits it, closes it, picks another panel for it, or drags it to a new place.
- Dragging the gap between two panes resizes them.
- A click in a pane moves the keyboard to it, and a nav tab or view key moves it to that view's pane.
- Ctrl+L opens the layout editor, and Ctrl+Arrow moves the keyboard to the neighbouring pane.
- The layout is saved as `pane_layout` in config.toml, a line you can write by hand.
- `nokkvi layout` sets a built-in layout or a written one, and `nokkvi focus-pane` moves the keyboard between panes.
- In a window too small for its panes, the focused view fills the window until it grows.
- A play started from a pane beside the queue keeps the keyboard in that pane.
- Settings → Interface → Edit Layout… opens the layout editor.
- With the queue in a narrow pane, the library browser and Find Similar open full-size, and the panes return when it closes.
- A row dragged from a Songs, Albums, Artists or Genres pane drops into the queue's pane at the row under the pointer.
- Escape closes the layout editor.
- Cover, Visualizer and Lyrics are panels of their own, so the three layers of Now Playing can each sit in a separate pane.
- A Visualizer pane draws the visualizer at the pane's full size, and takes it from the bottom band and the cover.
- A Lyrics pane shows the lyrics over the frosted cover, and keeps that backdrop in MilkDrop mode.
- Beside a Cover or Now Playing pane, a Lyrics pane drops the frosted cover for a plain backdrop.
- The Stage layout puts the cover over the queue, the lyrics beside the main view and the visualizer along the bottom.
- In the layout editor, the player bar and the top navigation bar drag to the top or bottom of the window or of any pane.
- A bar docked on a pane is as wide as that pane, and the bottom-band visualizer and toasts follow the player bar there.
- With the side navigation, the sidebar drags to the left or right of the window or of any pane.
- A pane can hold several panels as tabs, such as Lyrics, Cover, Visualizer and Albums, and shows one at a time.
- Clicking a nav tab for a view kept as a pane tab brings that tab up.
- Ctrl+Tab and Ctrl+Shift+Tab step through a pane's tabs.
- A layout edit that would leave a pane without room is refused with a toast.
- A pane's tabs show their names while the pane is wide enough, and icons in a narrower one.
- The main view's pane can be closed: the largest pane showing a pinned view takes over the nav tabs.
- Cover Pane Fit sets how Cover and Now Playing panes size the cover: its own shape, cropped to fill, or stretched.
- A cover pane's right-click menu sets its fit, whatever the artwork column's display mode.
- Ctrl+Arrow reaches every pane that shows a list, wherever it sits in the next column or row.
- The ring around the focused pane shows after a key press or a pane click and goes a few seconds later.
- A pane dragged in the layout editor leaves a marked place and carries a name tag at the cursor.
- A Track Info panel shows the playing song's title, artist, album and format, sized to its pane.
- The player bar can be a pane of its own, so it can sit beside another pane such as Track Info.
- The layout editor opens on any layout, including one whose panes have no room to spare.
- A Player Bar pane can be as short as the bar, and a Track Info pane a few lines tall.
- A pane grows to make room for a bar, the sidebar or tabs added to it.
- A gap dragged past a pane's minimum size stops exactly at that minimum.
- A Metadata Strip panel puts the player bar's one-line metadata strip in a pane anywhere in the layout.
- While a Metadata Strip pane is on screen the bars carry no strip; it returns to its bar in Settings and Theater Mode.
- A Metadata Strip pane can be as short as the strip's one row.
- Settings → Interface → Player Bar: Queue Mode Buttons and Audio Mode Buttons choose which mode buttons the player bar shows.
- A mode button turned off stays in the player bar's overflow menu, where it still shows its state and toggles.
- With every mode button turned off, the player bar keeps only its overflow menu.
- Show Active Mode Buttons brings a turned-off mode button back to the player bar while its mode is on.
- Right-click the player bar to set its style, its Seekbar Style and which mode buttons it shows.
- A Seek Bar panel puts the seek bar in a pane of its own, as wide and as tall as the pane.
- While a Seek Bar pane is on screen the player bar carries no seek bar; it returns in Settings and Theater Mode.
- With its seek bar in a pane, the player bar keeps more mode buttons out of the overflow menu.
- A Seek Bar pane's right-click menu sets the Seekbar Style.
- A Seek Bar pane can be as thin as the Metadata Strip's one row.
- Keep Square on a Cover or Now Playing pane sizes the pane to the cover's own shape, with nothing padded or cropped.
- A square cover pane steps aside when the list beside it would be squeezed, and returns when the window grows.
- A Track Info pane with room lists the playing song's details under its name, the rows Get Info shows.
- The Track Info details follow the playing song and refresh when its rating, favorite or play count changes.
- For a radio station, Track Info lists the stream's address, codec, bitrate and sample rate.
- In a pane, the Auto artwork column shows beside the list when there is room, and is never stacked above it.
- The Blank layout starts from one empty pane, and the main view is a panel you place like any other, or leave out.
- In a layout without a main view, a nav tab opens its view in the largest view pane, which becomes the main view's pane.
- In a layout with no view pane at all, a nav tab opens its view over the panes.
- The same tab again, or Escape, brings the panes back from a view opened over them.
- With no list on screen, the list keys do nothing and no nav tab is lit, while the playback keys work as usual.
- A Navigation panel puts the view tabs and the Harbour button in a pane of any size.
- While a Navigation pane is on screen the top bar or sidebar is hidden, and returns wherever the panes are not shown.
- The layout editor's Save chip keeps the layout on screen under a name, and each saved layout gets a chip beside the built-in ones.
- A saved layout brings back its panes and where the bars were docked.
- `nokkvi layout <name>` applies a saved layout, `layout save <name>` saves the one on screen and `layout delete <name>` forgets one.
- Saved layouts live in config.toml as `saved_layouts`, one line each that can be written by hand.
- A saved layout's size toggle in the layout editor makes it the layout while the window is that narrow or narrower.
- When the window grows past a layout rule's width, the layout you had before comes back.
- Changes to the panes while a layout rule's layout is on screen are saved to that layout, with no Save needed.
- Another layout picked while a layout rule holds stays until the window's size changes which rule holds.
- Layout rules wait for a resize to settle and for the layout editor to close before they switch layouts.
- `layout_rules` in config.toml and `nokkvi layout rule` take width, height, portrait and landscape conditions.
- A pane's lock button in the layout editor keeps its width or height in pixels when the window resizes.
- The player bar in a pane of its own grows with the pane, up to twice its size.
- The app menu button and the Harbour button can each sit at either end of the top bar or the sidebar.
- Right-click either button for Move to Other End; the app menu's end is also a switch under Settings → Interface → Navigation.
- A Navigation pane lists the app menu as a Menu item beside the views, at the end the setting names.
- A Navigation pane's items have the right-click menus of the bars' tabs and buttons: Hide Tab, Hide Button and Move to Other End.
- A Navigation pane's tabs reorder by dragging, as on the top bar and the sidebar, and all three share one order.
- Harbour drags among a Navigation pane's tabs; the top bar and the sidebar show it at their start when it comes first.
- A written layout takes a pixel size for one side of a split, as in `row(300px, queue, main)`.
- A short Navigation pane shows its items as a row, and a taller one as a list with icons and labels.
- A Navigation pane's text and icons grow with the pane, and it follows the tab order, the hidden tabs and Nav Display.
- Settings → Interface → Lock Pane Sizes makes the gaps between panes resize them only while the layout editor is open, off by default.
- A Lyrics pane's right-click menu sets the lyrics' alignment, word highlight and cover blur.
- A Visualizer pane's right-click menu picks the visualizer mode: Off, Bars, Waveform, Scope or MilkDrop.
- A Metadata Strip pane's right-click menu sets the strip's visible fields, labels, merged mode and field separator.
- A pane menu that lists settings ends them with Reset to Defaults, which puts that menu's settings back to their defaults.
- Settings → Interface → Visible Tabs hides any of the seven tabs from the top bar and the sidebar.
- A hidden tab keeps its place in the tab order, so showing it again puts it back where it was.
- Right-clicking a tab offers Hide Tab.
- Right-clicking the Harbour button offers Hide Button.
- A hidden tab's view still opens from its hotkey and from `nokkvi switch-view`.
- Settings → Interface → Visible Buttons hides the Harbour button and the library picker.
- The app menu button can't be hidden.
- With number keys following the tab order, the numbers count only the tabs that show.
- Focus Navigation's highlight skips hidden tabs and a hidden Harbour button.
- With fewer tabs showing, the top bar's tab labels stay full size in a narrower window.
- With tabs hidden, the top bar's title, artist and album stay visible in a narrower window.
- The hidden items are saved as `nav_hidden_items` in config.toml.
- Settings → Interface → Toolbar Style: Compact makes the sort and search bar a one-line strip whose sort menu, buttons and search work in place.
- The Compact toolbar never changes height, so the list under it never moves.
- In the Compact toolbar, click the open stretch of the strip or press `/` to search.
- The Compact toolbar's search field shows a box while it holds a query.
- On a narrow Compact toolbar, a search in progress takes the buttons' room and keeps the count; the buttons return when the search ends.
- A narrow Compact toolbar keeps its count beside the resting search icon, and drops the total duration before the count.
- A Queue in a pane beside other panes shows the list alone, without the cover, lyrics and visualizer column.
- The layout editor's bar sets where the navigation is (Top, Side or None), so hiding it needs no trip to Settings.
- In the layout editor, the top navigation's handle has a Hide button.
- Split right and Split down on the player bar's handle turn the bar into a pane with a new pane beside or under it.
- In the layout editor, a dot on the gap between two panes draws a hairline in that gap, and a second press removes it.
- A written layout draws that hairline with a trailing `line`, as in `col(10, navigation, main, line)`.

### Changed
- The mini player is now its own Player Bar Style setting, no longer a choice of Metadata Strip.
- A config that had Metadata Strip set to Mini Player keeps its mini player.
- The mini player can be combined with a metadata strip in the top bar.
- Harbour's Instant Mix leaves the queue, the Playing From header and a playing station alone until the mix is ready to play.
- A toast says an Instant Mix is being built until it plays.
- An Instant Mix that is ready after you started something else is dropped, where it replaced what you had just played.
- The right-click menus are grouped by dividers: what plays now, what adds, what opens a panel, then what is about the row.
- Delete Playlist and Delete Station sit last in their menus, under a divider of their own.
- Top Songs shows a star in the library menus, as in the queue's menu.
- Settings → General → Enter Behavior is renamed Enter / Click Behavior, and its description says what each option does to the queue.
- Auto-hide Toolbar is off by default: the sort and search bar stays open unless you turn it on under Settings → Interface.

### Fixed

- Pausing and resuming a radio station no longer tells Navidrome that your last queue song is playing.
- With Repeat One on, every lap of a song is scrobbled, where every second lap went uncounted.
- With Repeat One on, a song no longer stops and reloads at the end of every second lap.
- A play the server had not accepted by the song's end is no longer sometimes counted for the next song.
- A song played again from its start (its row clicked again, or Stop then Play) counts as its own play.
- A song played again from its start is announced to Navidrome as playing again.
- The song restored at launch is announced to Navidrome as playing when you first press Play.
- A song stopped or paused in its first two seconds is announced to Navidrome only once it plays again.
- Resuming a paused song with the player bar's Play button announces it to Navidrome as playing again, as the play/pause hotkey already did.
- A scrobble the server answers after the next song has started no longer leaves that song uncounted.
- With Consume and Repeat both on, Autoplay adds songs as the queue empties, where the music stopped.
- Rating and favorite notifications show `&`, `<` and `>` in song names as they are where the notification service renders markup.
- After the desktop's notification service restarts, a rating reminder no longer takes over another application's notification.
- Sorting or shuffling the queue stays on the playing row when the same song is queued twice.
- Starting a library play from a radio station no longer tells Navidrome your last queue song is playing while the station still sounds.
- While a library play started from a radio station loads, the player bar and MPRIS name the station, not your last queue song.
- Switching from a radio station back to the queue no longer resets the queue song's listening time, which could lose its scrobble.
- With Auto-Follow Playing off, sorting the queue centres the playing row when the same song is queued twice.
- An Instant Mix that finds nothing no longer clears the Playing From header or stops a running queue load.
- Instant Mix says when the server failed its requests, where it reported that no similar songs were found.
- Add to Mix on a multi-selection in the Songs view adds every selected song, where it added only the clicked one.

### Removed

## v0.33.1 — 2026-11-30

### Added

- Settings → Interface → Number Keys Follow Tab Order makes 1 to 7 open the first to seventh tab, wherever you dragged them.
- With number keys following the tab order, a tab on any other key keeps its view.
- With number keys following the tab order, a number bound to something other than a tab keeps it.
- With number keys following the tab order, each tab's row in Settings → Hotkeys says which number opens it.

### Changed

- Monstercat smoothing in the Bars visualizer uses far less CPU on wide windows.
- Bars and lines in the visualizer fall more slowly, at cava's own speed.

### Fixed

- Saving smart playlist rules no longer warns that the playlist changed when the server had only re-evaluated it.
- Saving smart playlist rules now warns when the playlist was made public or private elsewhere meanwhile, instead of reverting that.
- In the smart playlist rules editor, Ctrl+Enter now previews while a text field has focus.
- The Bars and Lines visualizers no longer draw stereo music an octave too low.
- The visualizer's Lower and Upper Cutoff Freq now cut at the frequencies they name on stereo music, instead of an octave above.
- Bars and Lines no longer understate bass and mids that are out of phase between the left and right channels.
- Raising the visualizer's Upper Cutoff Freq past about 11 kHz shows treble, not a mirror image of the stereo difference.
- Bars, Lines and Scope update 60 times a second on mono files, up from 30.
- Bars and Lines no longer flicker on frequencies the music does not contain, from small gaps in the audio they analysed.
- Bars and Lines no longer show the wrong frequencies on streams whose sample rate is below twice the Upper Cutoff Freq.
- Bars and Lines no longer show the wrong frequencies on files above 384 kHz.
- MilkDrop presets no longer read a mono file as separate left and right channels.
- The visualizers read the front left and right channels of surround files, instead of mixing up all channels.

## v0.33.0 — 2026-11-28

### Added

- The equalizer has a Parametric view beside the ten sliders: up to 32 bands of peak, shelf and pass filters.
- Parametric bands are points on a response curve that can be dragged, with the wheel setting a band's width.
- Every parametric band value can be typed, with Tab and Shift+Tab moving between the fields.
- The Parametric view imports and exports Equalizer APO and AutoEq ParametricEQ.txt profiles.
- Parametric band lists can be saved as named profiles and switched from the equalizer's header.
- The Parametric view has an AutoEq search that finds your headphones and loads their profile.
- The AutoEq headphone list is downloaded from GitHub only when you open that search.
- An imported profile file or an AutoEq headphone is added to the saved profiles under its own name.
- Every server and user you log in to is saved as an account, without its password.
- Switch Account in the app menu moves to another saved account with no password while its session is still good.
- Shift+U opens the account switcher.
- The login screen lists your saved accounts.
- Clicking a saved account on the login screen logs in to it while its session is still good.
- A saved account whose session has ended is marked password needed.
- Picking an account marked password needed opens the login form with its server and username filled in.
- Saved accounts can be removed from the login screen and from the account switcher.
- The `nokkvi accounts` command lists the saved accounts and the one in use.
- The `nokkvi switch-account user@server` command switches to a saved account.
- `nokkvi status` reports the account in use.
- The app menu has Close to Tray above Quit while the tray icon is on.
- Drag a tab along the top bar or sidebar to move it.
- The tab order is kept across restarts.
- Escape while dragging a tab puts it back where it was.
- Settings → Interface → Reset Tab Order puts the tabs back in their original order.

### Changed

- A paused or stopped visualizer now holds still once its bars have fallen, so an idle nokkvi uses almost no CPU.
- The Harbour sea pauses while nothing plays and the window is unfocused or untouched for a minute.
- A paused Harbour sea resumes where it stopped.
- While paused, long now-playing titles rest at their start instead of scrolling.
- Hovering a resting now-playing title scrolls it.
- Playing music now uses a fraction of the CPU it did.
- The Harbour scene animates at 60 fps on high-refresh displays, which cuts its CPU use while music plays.
- A boosting equalizer curve now lowers the overall level by its largest boost, so presets like Bass Boost play about 5 dB quieter.
- Changing the equalizer while music plays now fades to the new curve over 20 ms instead of switching at once.
- The app menu keeps Settings and About in a group of their own, between dividers.
- A tab in the top bar or sidebar opens when the mouse button is released instead of when it is pressed.

### Fixed

- A count of one reads singular, like 1 song, 1 album or 1 play, instead of 1 songs.
- Harbour's Most Played genres read 1 of your top tracks instead of 1 of your top track.
- Leaving the Harbour view with the visualizer off now stops the background audio analysis it had started.
- Equalizer boosts no longer distort loud music.
- An equalizer setting that fails to save now says Failed to save once, not twice.
- Dragging an equalizer slider no longer shows an empty notification box above the player bar.
- Text typed into a search box after clearing it with its X button keeps the app's font.
- Logging in to another server now follows that server's library updates instead of the previous server's.
- Quit in the app menu and the tray now waits briefly for unfinished background work, as the window's X does.
- With the nav bar hidden, the app menu opens above its button, so clicking the button again closes it.
- A wrongly typed value under `[settings]` in config.toml no longer makes nokkvi ignore and delete the settings beside it at startup.
- A wrongly typed value under `[settings]`, `[hotkeys]` or `[views]` in config.toml keeps the value already in use.
- When config.toml reloads, a warning names any value under those three sections that couldn't be read.

## Older releases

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
