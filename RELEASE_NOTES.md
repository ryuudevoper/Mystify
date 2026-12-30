# Mystify 0.9.10

## What's new

- **Local files upgrades (Spotify import, tag & artwork fixer, and local mixes):**
  - Import local audio files directly to your Spotify Cloud Local Files playlist, browse both on-disk and Spotify Cloud Local Files in a unified Local Files view with cached indexing, and enjoy faster scanning.
  - Added a built-in metadata, cover artwork, and lyrics fixer for local audio files (Fix artwork & info in track menus) with safe atomic tag writes.
  - Added a For you tab in Local Files with automatically generated mixes based on your local library.
  - Fixed a duration bug where short local tracks (under ~86 seconds) could display 1,000x too long.
- **Discover Weekly controls & clickable track sorting:**
  - Filter Discover Weekly with Spotify's genre and mood pills directly above the tracklist.
  - Dismiss songs from Discover Weekly with the hover X button (and bring them back anytime with Restore hidden songs).
  - Click track list column headers (Title, Album, Date added, Duration, and more) to sort playlists, albums, search results, and Liked Songs.
- **Appearance, Audio Visualizer & Full Mix editor:**
  - Added a Fluid motion mode for Moving background with smooth 30 FPS drifting color orbs alongside the Classic mode.
  - Added a Dynamic cover theme scope switch (Whole app or Lyrics & full-screen) under Dynamic accent from cover art, plus smooth cover-color fades between songs in Lyrics and Full-Screen views and a subtle readable cover gradient in the flat Mystify layout.
  - Added a Glass tint slider in Settings -> Appearance alongside Glass blur and Glass opacity, a Cover shape switch (Circle or Rounded) for the playback bar, and customizable Audio Visualizer styles (Ring, Bars, Wave, Mirror, or Off) and color palettes (Cover, White, Rainbow, Sunset).
  - Brought the full Spotify-style Mix transition editor (draggable waveforms, interactive Volume/EQ/Filter curves, minimap, Effects, Looping, Undo/Redo, and fullscreen expand) to the Liquid Glass layout as well.
- **Listening stats charts & preinstalled Song Sections extension:**
  - Added a Daily activity listening trend chart with a daily average line, proportional Time of day circles (Morning, Afternoon, Evening, Night), a By day of week bar chart, and a Top 5 / Top 10 switcher directly inside Listening stats.
  - Added a preinstalled bundled Song Sections extension (`song-sections.js` in Settings -> Extensions) to bookmark A-B song sections (`Shift+I` / `Shift+O`), loop a section (`Shift+L`), or enable Sections-only mode (`Shift+P`) to play only your saved sections across a playlist.
- **Bug fixes & reliability:**
  - Collaborative playlists now appear in the Add to playlist (`+` / heart) menu, allow editing, and display collaborator names in the playlist header.
  - Right-clicking songs in Recently Played now opens the full track menu (Add to Liked Songs, Add to playlist, Queue, Play once, Snooze, Go to artist, Track radio, and more).
  - Fixed Discord Rich Presence briefly dropping or showing a finished timestamp when starting or pausing a track by falling back to track metadata duration, clamping reported position, and reporting `0.0` playback speed while paused or loading.
  - Fixed maximized windows getting cut off or oversized when moving between monitors with different resolutions or DPI scales on Windows.
  - Cut the Bluetooth/output disconnect recovery pause from a hardcoded 1-second sleep down to a 60 ms fast retry (with progressive backoff) and skipped unnecessary fade-out waits on already-disconnected audio streams.
  - Bounded UPnP/DLNA/Sonos XML HTTP responses to 1 MiB to prevent unbounded memory reads, and added a portable Linux XDG installer script (`packaging/linux/install-linux.sh`).

## Downloads

| File | Use it to |
| --- | --- |
| `Mystify-0.9.10-Setup.exe` | Install Mystify on Windows 10 or 11 |
| `Mystify-0.9.10-Portable.exe` | Run Mystify without installing |
| `SHA256SUMS.txt` | Check the SHA-256 hash of each download |

The Windows builds are unsigned. Compare the SHA-256 hash of your download with its entry in `SHA256SUMS.txt` before running it.
