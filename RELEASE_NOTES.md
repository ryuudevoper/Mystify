# Mystify 0.9.6

## What's new

- **Lower GPU usage and smoother performance:**
  - Switched **Maximum** graphics quality to automatic quality scaling so frames stay full quality under budget and step down only when large frames take longer.
  - Defaulted **Graphics Off** to a 60 fps cap instead of uncapped refresh rates on high-Hz displays, and throttled focused **Desktop behind the glass** capture to 30 fps.
  - Switched **Medium** (and automatic step-down) glass blur to hardware trilinear filtering (4x-8x fewer texture fetches), added zero-`pow` fast paths for sharp rectangles and circular corners, and stopped unfocused desktop brightness springs from triggering 60 fps full-window redraws.
- **35% smaller Windows download and lower RAM usage:**
  - Optimized the release build profile (`opt-level = "s"`, full LTO, single codegen unit, symbol stripping) while keeping audio DSP, codecs, crypto, image, and GPU crates at maximum speed — cutting `Mystify.exe` from ~51.6 MB down to ~33.3 MB with no features removed.
  - Added copy-on-write PlayPlay memory sharing and cached import tables (cutting per-track PlayPlay RAM from ~44 MiB to a few hundred KiB) plus zero-allocation cover mipmap generation.
- **Real-time Pitch & Musical Key Shifter (Piano UI):**
  - Added a **Pitch & Key Shifter** section under **Settings → Audio** with a stereo-linked real-time pitch shifter (`-12` to `+12` semitones, bit-transparent zero-CPU bypass at `0 st`).
  - Includes an interactive 12-key piano keyboard with **Camelot + Musical Key** labels (`8B / C Maj`, `5A / C Min`, Major/Minor toggle), `-1` / `+1` step buttons, slider, Reset, and an **All tracks / Current song** scope toggle.
- **DLNA / Sonos MP3 streaming & Samsung TV fixes:**
  - Converts local audio, cached Spotify tracks, and in-progress downloads on the fly to 192 kbps MP3 for DLNA/UPnP and Sonos receivers (passing compatible local MP3 files through unchanged).
  - Fixes Samsung D-series TV track handoffs, automatic queue advance, multi-interface LAN discovery, and device availability when Spotify Connect is off or offline.
- **Local files in Windows media controls, Spotify Connect & Liked Songs:**
  - Fixed local file cover art in Windows SMTC / Fluent Flyouts, resolved remote `spotify:local:` metadata instead of showing `"Loading track…"`, fixed the Liked Songs heart toggle for local tracks, allowed Connect transfer of local files into Mystify, and added a clear notice when attempting to transfer a local file to another device.
- **Spotify Connect Liked Songs, Track Radio & Unfocused Lyrics fixes:**
  - Fixed Spotify Connect Liked Songs track selection (decoding `playlist/v2` `itemId` UIDs), added cache-first lookup for instant mobile taps in large Liked Songs libraries, and improved cold-start transfer.
  - Fixed **Go to track radio** so the selected song plays first before advancing into recommended radio tracks.
  - Fixed synced lyrics desyncing and stuttering at 1 fps whenever another window had focus (and added next-line wakeups for Mini Player lyrics while unfocused).

## Downloads

| File | Use it to |
| --- | --- |
| `Mystify-0.9.6-Setup.exe` | Install Mystify on Windows 10 or 11 |
| `Mystify-0.9.6-Portable.exe` | Run Mystify without installing |
| `SHA256SUMS.txt` | Check the SHA-256 hash of each download |

The Windows builds are unsigned. Compare the SHA-256 hash of your download with its entry in `SHA256SUMS.txt` before running it.
