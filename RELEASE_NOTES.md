# Mystify 0.9.7

## What's new

- **Major Desktop Glass & Liquid Glass GPU reductions:**
  - Added DXGI dirty-rect and move-rect filtering to Windows **Desktop behind the glass** capture so animations outside Mystify's window (other apps, taskbar updates, browsers) no longer trigger D3D11 copies, mip generation, staging readbacks, or full-window redraws; cached mipmap validity so window moves don't regenerate unchanged mips.
  - Removed expensive chromatic dispersion and light spill from the full-window desktop background glass sheet while keeping frosted blur, refraction, and dim intact, and tuned stationary desktop capture cadence to 20 fps focused / 1 fps unfocused (dragging stays 60 fps).
  - Optimized the **Maximum** Liquid Glass shader: eliminated dead `lod < 1` bicubic fetches, switched blurred half-resolution glass interiors to single-tap hardware trilinear filtering (8x fewer fetches), cut rainbow rim supersampling fetches by up to 12x, and tightened automatic quality step-down budget to `10 ms`.
- **Overhauled crash reports & live debug logs:**
  - Added a Windows native fatal exception handler (`SetUnhandledExceptionFilter`) for access violations, stack overflows, and driver faults alongside Rust panics, plus `wgpu` uncaptured error and device-lost logging.
  - Wired up a global logger (`log::Log`) and continuous rotating live session logs (`logs/session.log` and `logs/session-prev.log`) so warnings, errors, and events are never lost on freezes or hard crashes.
  - Fixed an older CSS template bug that could corrupt `last-crash.log` (automatically cleans invalid crash logs on launch, guards `open_file` to `.css`, and opens the logs folder directly).
  - Added a **Performance Profile** section to `debug.log` with rolling 10-second rendered FPS, presented vs. skipped frames, full vs. partial redraws, DXGI desktop capture counts, active redraw drivers, and automatic logging of settings, focus, window, audio, and Spotify Connect transitions.
- **Track Radio seed retention:**
  - Preserves an owned snapshot of the selected track when starting **Go to track radio** from Home cards, queues, or playlists so the selected song still plays first even if Spotify omits it and the follow-up metadata request fails.

## Downloads

| File | Use it to |
| --- | --- |
| `Mystify-0.9.7-Setup.exe` | Install Mystify on Windows 10 or 11 |
| `Mystify-0.9.7-Portable.exe` | Run Mystify without installing |
| `SHA256SUMS.txt` | Check the SHA-256 hash of each download |

The Windows builds are unsigned. Compare the SHA-256 hash of your download with its entry in `SHA256SUMS.txt` before running it.
