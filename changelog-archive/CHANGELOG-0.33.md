# Changelog — v0.33.x archive

Releases v0.33.0–v0.33.1, covering 2026-11-28 → 2026-11-30. The current changelog (v0.34.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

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
