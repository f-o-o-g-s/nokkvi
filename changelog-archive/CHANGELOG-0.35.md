# Changelog — v0.35.x archive

Releases v0.35.0–v0.35.1, covering 2026-12-08 → 2026-12-12. The current changelog (v0.36.0 onward) lives in [CHANGELOG.md](../CHANGELOG.md).

## v0.35.1 — 2026-12-12

### Added

- Over the Cover on Now Playing's and Browsing Art's right-click menus takes the lyrics or visualizer off that pane alone.
- A pane that leaves a layer off hands it to the next pane that can show it, and Theater Mode keeps both.
- A layout spec writes those choices as `now-playing:cover`, `:lyrics` or `:visualizer`, so each saved layout keeps its own.
- Now Playing's right-click menu picks the visualizer mode under Visualizer Mode while that pane shows the visualizer.
- The Browsing Art pane's right-click menu opens with a bold title naming what it follows, such as Album, Artist or Playing song.
- The layout editor's panel picker groups the panels under Views, Playing song and Controls.
- Hovering the Now Playing pane, or Browsing Art on the playing song, reveals the Enter Theater Mode icon the Queue's cover has.
- Theater Cover Fit in Settings sets how Theater Mode shows the cover: Native, Crop to Fill or Stretch.
- Theater Mode's right-click menu lists the same three cover fits.

### Changed

- The Cover pane is folded into Now Playing, and saved layouts load a Cover pane as Now Playing showing the cover alone.
- A layout that held both Cover and Now Playing keeps the first and leaves the other pane empty.
- A bar docked on that emptied pane goes back to its usual place.
- A Now Playing pane that draws neither the lyrics nor the visualizer keeps its cover under Cover Art: Hide everywhere.
- The Artwork pane is renamed Browsing Art.
- Theater Mode's cover no longer follows the Artwork Column mode.

### Fixed

- Variable fonts such as Inter Variable or Adwaita Sans draw bold titles bold again, including through System Font.
- A touchpad swipe on a plain lyrics sheet below 65% Lyrics: Text Size moves the lines as far as the finger.
- A playing visualizer that no pane or bottom band shows no longer redraws the window every frame.
- An edit to config.toml is no longer undone by a setting changed in the app within the next tenth of a second.
- An edit to one config.toml section made just before the app saves another now loads at once instead of at the next launch or edit.
- Saving a new EQ band or profile no longer leaves config.toml's sections out of order until the next save.
- Bars visualizer borders and gaps draw the same width on every bar at any Interface Scale, instead of a pixel wider on some.

## v0.35.0 — 2026-12-08

### Added

- The sfx config folder gets a README listing the filename that replaces each sound.
- The font picker offers System Font, which follows your desktop's sans-serif font.
- Lyrics: Text Size in Playback settings makes lyric text 50% to 200% of its usual size on every lyrics panel.
- Lyrics: Other Lines sets how far the lines around the current one fade: Bright, Normal, Dim or Faint.
- The Lyrics pane's right-click menu lists Other Lines with its other lyric settings.
- Interface Scale zooms the whole window from 50% to 200%, in Settings or with Ctrl+= / Ctrl+- / Ctrl+0.

### Changed

- The UI sound effects are new, original sounds in a dance-arcade style.
- Changing the sort or a setting now plays a short record scratch.
- Unchanged copies of the old sounds in the sfx config folder are deleted at launch so the new sounds play.
- Text uses the font's kerning everywhere, so letter pairs like AV and To no longer sit loose in titles.
- Letters the chosen font lacks are borrowed from an installed fallback such as Noto Sans, not always Fira Sans.

### Fixed

- Toolbar counts, tab names and EQ profile names are sized by the font you picked, so they fit without early cuts.
- A playlist description in the queue's hover panel wraps by your font and keeps its line breaks.
- The Font Family setting called the bundled Fira Sans "(system default)"; it now reads Built-in (Fira Sans).

### Removed

- nokkvi no longer copies its built-in sounds into the sfx config folder.
