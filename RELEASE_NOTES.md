# Mystify 0.10.3

## What's new

- Sign-in TLS root fix (#199): bundled Mozilla's `webpki-roots` alongside OS native certificates in `reqwest` so Spotify login (`accounts.spotify.com` / Certainly Root R1) succeeds even on Windows systems whose certificate store has not lazily cached newer root CAs, and added sanitized auth diagnostics to debug logs.
- Bulk remove, own profile, `spotify:` links & cleaner lyrics (#192, PR #196 & #197 by @zFra65): remove multiple selected songs at once from the multi-select bar, `Delete`, or right-click with 30 s `Ctrl+Z` undo; click your account card in Settings to open your own profile; enable "Open Spotify links in Mystify" under General on Windows to handle `spotify:` links; and optionally hide the bottom Lyrics toolbar buttons.
- WebP playlist covers (#198): added WebP decoding and cover download support so Spotify playlist covers served as WebP load reliably instead of staying blank.
- Animated Covers extension & `setCoverVideo()` fix (PR #193 by @omar-bakrr): fixed extension-supplied cover videos so they play independently of Spotify Canvas with clean `1:1` square aspect ratio, and included the opt-in Animated Covers extension (disabled by default under Settings -> Extensions).
- Steady lyrics while side panels move (PR #194 by @zFra65): lyrics scale smoothly without frame jumps when the left or right panels open and close.
- macOS lock screen & screen saver display (PR #195 by @zFra65): optional setting to show the current song on the macOS lock screen and screen saver.
- Double-click to play on recommended songs (#186): aligned playlist recommended rows with the "Double-click to play songs" setting.

## Downloads

| File | Use it to |
| --- | --- |
| `Mystify-0.10.3-Setup.exe` | Install Mystify on Windows 10 or 11 |
| `Mystify-0.10.3-Portable.exe` | Run Mystify without installing |
| `SHA256SUMS.txt` | Check the SHA-256 hash of each download |

The Windows builds are unsigned. Compare the SHA-256 hash of your download with its entry in `SHA256SUMS.txt` before running it.
