<div align="center">

<img src="assets/logo-256.png" width="96" alt="Mystify logo">

# Mystify

**A fast, native Spotify client for Windows — GPU-rendered in Rust with no Electron or Chromium.**

[![Latest release](https://img.shields.io/github/v/release/Angelydapeely56/Mystify?style=flat-square&color=b69aff&label=release)](https://github.com/Angelydapeely56/Mystify/releases/latest)
[![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%2F%2011-3787e5?style=flat-square)](#getting-started)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584?style=flat-square)](#build-from-source)
[![MIT license](https://img.shields.io/badge/license-MIT-48c6a9?style=flat-square)](LICENSE)
[![Sponsor on GitHub](https://img.shields.io/badge/Sponsor-GitHub%20Sponsors-ea4aaa?style=flat-square&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/Livasky)
[![Support on Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20Mystify-ff5e5b?style=flat-square&logo=ko-fi&logoColor=white)](https://ko-fi.com/livasky)

[**Download for Windows**](https://github.com/Angelydapeely56/Mystify/releases/latest) · [**Overview**](#about-mystify) · [**Features**](#core-features) · [**What's new**](#whats-new-in-0102) · [**Customize & Build**](#customize--build) · [**Build from source**](#build-from-source)

</div>

<p align="center">
  <img src="docs/images/home.webp" alt="Mystify Home page in Liquid Glass layout">
</p>

> [!NOTE]
> **This is an unofficial fork** of [Angelydapeely56/Mystify](https://github.com/Angelydapeely56/Mystify). Mystify is the work of its authors, and the other downloads and links on this page lead to their official version, which does not include the changes below. Please report problems with living lyrics [here](https://github.com/ryuudevoper/mystify-letras-vivas/issues), not to them.

## Living Lyrics

What this fork adds. All of it is optional: **Settings > Audio > Living lyrics** has one switch that brings back the official lyrics, and one for each part.

- **Moving colors** from the cover or the video, with the dark of the app between them. They pulse with the bass, take more room while nobody sings and spread into the next song. Light, high beats give them a soft glimmer.
- **Depth:** the sung line is in front, and the others are smaller, fainter and blurred until you scroll. Words come forward with the voice, and the next line glides in just before it is sung.
- **Colors that react** to the pointer, to touch and to how a phone is tilted, also behind the big player.
- **Calls on Discord (Windows):** the music goes down when someone talks, not for the noise of an open microphone, with an amount for each person. Only for invited people so far.
- **A small player and the sung line on the taskbar (Windows)** while the window is minimized or behind others. The line comes with its translation, if the lyrics are open.
- **Words in time:** where the source of the lyrics does not know when each word is sung, the app listens to the song and lights them with the voice.
- **Your year in music:** the artists and songs you played most in the last twelve months, told in pictures. Not the official recap of Spotify.
- **Settings to take along** to another computer, a phone or a friend, without your account, history or playlists.
- **A clean uninstall** that removes everything the app has kept.
- **Translation below each line**, in the language of the app, where the Musixmatch community wrote one. The title, artist, length and Spotify ID of the song are sent there. This access is unofficial and may stop working.
- **The song next to the lyrics**, with its video behind the panel.
- **The same colors in the mini player.**

## Updates and Android

- **Updates:** an icon tells when there is a version of Mystify that living lyrics were adapted to, or a new version of living lyrics. It explains what is new and asks before it installs anything. The app reads the [list of versions](https://github.com/ryuudevoper/mystify-letras-vivas/blob/main/versoes.json) for this. It can be turned off under **Settings > System > Updates**.
- **Android:** the same app with a layout of its own for telephones, controls in the notifications and music that goes on in the background, a widget for the home screen and lyrics on the whole screen when the phone lies on its side. The button on headphones pauses with one click, skips with two and goes back with three, which can be turned off under **Settings > Audio**. A song is pushed aside to queue it, the player follows the finger that pulls it down, and the app saves energy on a low battery. The library also shows in Android Auto, once unknown sources are allowed there. See [docs/android.md](docs/android.md) to build it.
- **Devices:** a song chosen while another device plays starts on that one, moving playback is asked for again until the device takes it up, and media keys and notifications control what plays.
- **Portuguese:** the texts that were still in English are translated.

**[Download this fork for Windows and Android](https://github.com/ryuudevoper/Mystify/releases/latest)**, [build it from source](#build-from-source) with this repository's address, or add these changes to an installed official Mystify with [Letras Vivas](https://github.com/ryuudevoper/mystify-letras-vivas) (in Portuguese). The terms of [LICENSE](LICENSE) and of the parts listed [below](#feedback-disclaimer--license) apply here as well.

---

## About Mystify

Mystify is an independent desktop client for your Spotify library and local music collection, written from the ground up in Rust. Instead of wrapping a web browser in Electron or Chromium, Mystify draws its interface directly on the GPU using a custom `wgpu` UI toolkit (`rust-glass`). That keeps startup quick, scrolling responsive, and memory and VRAM usage low — even while you leave it open all day alongside games or heavy creative apps.

Everything you expect from a daily music player lives in one native window: your playlists and local audio files, word-by-word synced lyrics, a 6/12-band equalizer with a live spectrum, Friend Activity, a followed-artist **What's New** feed, local listening stats, and casting to network speakers. You can pin your library beside an album, unpin it to auto-hide on hover, resize the side panel, switch between translucent **Liquid Glass** and the flat **Mystify** layout, or shrink down to a compact mini player while you work.

> [!CAUTION]
> **Security warning — never run PowerShell commands from strangers:** Automated malware bots on GitHub regularly reply to issues and pull requests pretending to be developers with fake PowerShell "installers" or "fixes". **Mystify has no PowerShell installer or setup script.** Only trust official downloads and replies from [@Angelydapeely56](https://github.com/Angelydapeely56) and [@Livasky](https://github.com/Livasky) on [GitHub Releases](https://github.com/Angelydapeely56/Mystify/releases).

---

## Getting Started

1. Download **`Mystify-*-Setup.exe`** (Windows installer) or **`Mystify-*-Portable.exe`** (standalone, no install required) from [GitHub Releases](https://github.com/Angelydapeely56/Mystify/releases/latest).
2. *(Optional)* Windows builds are currently unsigned. You can verify your download against **`SHA256SUMS.txt`** on the release page:
   ```powershell
   Get-FileHash -Algorithm SHA256 -LiteralPath '.\Mystify-0.10.3-Setup.exe'
   ```
3. Launch Mystify, sign in with your Spotify account, and pick **This computer** in **Devices** to play audio natively. *(Features like Lossless/FLAC audio require a compatible Spotify Premium plan.)*

> **Support development:** Mystify is free and open-source, and every feature stays free for everyone. If you use Mystify daily and want to help support development, you can sponsor on GitHub or leave a voluntary tip on Ko-fi:
>
> [![Sponsor on GitHub](https://img.shields.io/badge/Sponsor%20on-GitHub%20Sponsors-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/Livasky) [![Support Mystify on Ko-fi](https://img.shields.io/badge/Support%20Mystify%20on-Ko--fi-ff5e5b?style=for-the-badge&logo=ko-fi&logoColor=white)](https://ko-fi.com/livasky)

---

## Core Features

### Native Performance & Offline Playback

- **Built directly on the GPU:** Written in Rust with `wgpu`, zero browser processes, fast cached startup, and hardware-accelerated layout and blur shaders.
- **Light on RAM and VRAM:** Large cached tracks stream from disk instead of sitting in memory, offscreen cover textures release automatically when minimized or sent to the system tray, and background repaints throttle down while the window is unfocused.
- **Automatic offline mode & downloads:** Mystify detects connectivity drops automatically and switches to your offline playlist downloads and local music files without needing a restart.
- **Full local music integration:** Scan local folders (MP3, FLAC, OGG, WAV, M4A), play them alongside Spotify tracks, drag them onto **Liked Songs**, and manage liked local tracks right inside your library.

---

### Layouts, Liquid Glass & Themes

Switch freely between **Liquid Glass** (frosted translucent surfaces, subtle moving album backgrounds, and optional **Desktop behind the glass** translucency) and the flat **Mystify** layout. In **Settings → Appearance**, you can tune **Glass blur** and **Glass opacity** sliders natively, turn on **Dynamic accent from cover art** so controls match the album playing, schedule automatic day/night themes, or browse built-in looks in the **Theme Gallery** (including light and dark presets).

<table>
  <tr>
    <td width="50%"><img src="docs/images/spotify.webp" alt="Flat Mystify layout"><br><sub><b>Flat Mystify layout</b> — clean panels, customizable accent colors, and full CSS/JS theming</sub></td>
    <td width="50%"><img src="docs/images/themes.webp" alt="Built-in Theme Gallery"><br><sub><b>Theme Gallery</b> — ready-made presets, copy/paste sharing, and live-reloading custom themes</sub></td>
  </tr>
</table>

---

### Audio Engine, Equalizer & Casting

Mystify uses its own Rust audio pipeline for gapless playback, loudness normalization, Lossless/FLAC streaming (Premium), and smart crossfade (up to 12 seconds, automatically avoiding overlaps between consecutive album tracks).

<p align="center">
  <img src="docs/images/equalizer.webp" alt="Mystify 6 and 12-band Equalizer with live FFT spectrum">
</p>

- **6-band & 12-band Equalizer + Pitch & Key Shifter:** Switch between Basic and Pro bands, load presets, apply sound effects, watch the live FFT frequency spectrum from either **Settings → Audio** or **Full-Screen Mode** (`F11`), and shift pitch/key in real time (`-12` to `+12` semitones) with an interactive 12-key piano and Camelot notation.
- **Per-device audio profiles:** Mystify remembers separate volume, normalization, and EQ settings for each output device (headphones, speakers, DACs), and can auto-pause when a device disconnects.
- **Smarter queue & shuffle:** Right-click Shuffle to pick **Random**, **Balanced** (spreads out artists), **Fresh** (prefers tracks you haven't heard recently), or **Smart shuffle**. Turn on **Keep queue when changing song** in **Settings → Audio → Everyday listening** to hold onto manually queued songs when switching playlists or tracks.
- **Multi-room & device casting:** Control Mystify remotely over **Spotify Connect**, or cast straight from the **Devices** picker to **Google Cast**, **Sonos** (with speaker groups and artwork), and **DLNA/UPnP** receivers on your local network.
  - Mystify streams 192 kbps MP3 to Sonos and DLNA/UPnP receivers. Compatible local MP3s play unchanged. Samsung D-series TVs need a complete, seekable file, so playback can take longer to start.

---

### Synced Lyrics, Discovery & Listening Stats

Lyrics are fetched concurrently from Spotify, LyricsPlus, BiniLyrics, and an LRCLIB search fallback so more of your library has timing data. Word-by-word highlighting tracks lead lines alongside overlapping vocals and supporting backing vocals, with romanization for Japanese, Korean, and Chinese tracks and a per-song timing offset saved via the clock button (applied in the mini player too).

<table>
  <tr>
    <td width="50%"><img src="docs/images/lyrics.webp" alt="Word-by-word synced lyrics"><br><sub><b>Synced lyrics</b> — word-by-word highlighting, overlapping vocals, romanization, and per-song timing offset</sub></td>
    <td width="50%"><img src="docs/images/sections.webp" alt="Customizing Home page sections"><br><sub><b>Customizable Home</b> — reorder or hide shelves, filter Liked Songs by genre/mood chips, and browse What's New</sub></td>
  </tr>
</table>

- **What's New feed:** Click the sparkles button in the header to see recent albums, singles, and EPs from artists you follow, filtered by `All`, `Albums`, or `Singles & EPs`.
- **Discover Weekly customization:** Use Spotify's genre and mood pills above the tracklist to refresh your recommendations. Click the selected pill again, or choose **All**, to return to the weekly mix. Choices appear when Spotify offers them for your playlist.
- **Quick discover & Friend Activity:** Sample new music quickly with **Quick discover** and follow what friends are listening to in the side panel.
- **Discover Weekly dismissals:** Hover a song and click **X** to hide it from that playlist in Mystify. Hidden songs stay hidden for your account on this computer, including during playlist playback. Use **Restore hidden songs** above the list to bring them back. Hiding does not sync dislikes to Spotify.
- **Private local listening history:** Press `Ctrl+H` to inspect your play history and listening stats (up to 100,000 plays). History stays strictly on your machine in `%LOCALAPPDATA%\mystify\listening\` and can be paused or cleared anytime under **Settings → General**.

---

### Everyday Workflow & Shortcuts

Drag single songs or multi-selections onto sidebar playlists, **Liked Songs**, or the Queue; click a liked track's heart to add or remove it across multiple playlists at once; click any cover art to open a zoomable lightbox (up to 300% zoom with drag-to-pan); use **Play once** or **Snooze song** (1/7/30 days) from track menus; and rely on native multi-monitor DPI scaling and touchscreen support.

| Shortcut | Action | Shortcut | Action |
| --- | --- | --- | --- |
| `Ctrl+K` | Global search | `L` / `Q` | Toggle Lyrics / Queue panel |
| `Ctrl+F` | Filter inside playlist or Settings | `Ctrl+Shift+M` | Toggle compact mini player |
| `Ctrl+J` | Jump to currently playing track | `Ctrl+Shift+L` | Toggle floating lyrics bar |
| `Ctrl+H` | Listening history & stats | `F11` | Toggle Full-Screen Mode |
| `Ctrl+Z` | Undo track removal (within 30 s) | `Esc` | Close modal or overlay |

---

## What's New in 0.10.3

- **Sign-in TLS root fix (#199):** Bundled `webpki-roots` alongside OS native certificates so Spotify sign-in works reliably on Windows PCs without cached newer root CAs (like `Certainly Root R1`).
- **Bulk remove, own profile, `spotify:` links & cleaner lyrics (#192, PR #196 & #197 by @zFra65):** Remove multiple selected songs at once via the multi-select bar, `Delete`, or right-click (with 30 s `Ctrl+Z` undo); click your account card in Settings to open your own profile; toggle **Open Spotify links in Mystify** under General on Windows; and optionally hide the bottom Lyrics toolbar buttons.
- **WebP playlist covers (#198):** Added WebP decoding and artwork download support so playlist covers served as WebP by Spotify always load.
- **Animated Covers extension & `setCoverVideo()` fix (PR #193 by @omar-bakrr):** Fixed extension cover videos so they play independently of Spotify Canvas with clean `1:1` square rendering, and bundled the opt-in **Animated Covers** extension (off by default under Settings → Extensions).
- **Steady lyrics & macOS lock screen (PR #194 & #195 by @zFra65):** Lyrics now scale smoothly without jumping when side panels open or close, and macOS builds can show the playing song on the lock screen and screen saver.
- **Double-click play on recommended songs (#186):** Aligned playlist recommended song rows with the **Double-click to play songs** setting.

See [GitHub Releases](https://github.com/Angelydapeely56/Mystify/releases) for earlier versions.

---

## Customize & Build

Mystify is built to be extended and restyled without touching Rust, and structured cleanly if you want to contribute to the app itself:

| Guide | What it covers |
| --- | --- |
| [**Extension Developer Guide**](docs/extensions.md) | Build one-file JavaScript extensions running in Mystify's sandboxed **QuickJS** runtime. Add toolbar buttons, context menus, keyboard shortcuts, settings panels, modals, playlist tools, and webhooks using `Mystify.*` APIs (plus Spicetify compatibility). Drop any `.js` file onto the window to install. |
| [**Theme & Scripting Guide**](docs/themes.md) | Author custom `.css` themes with variables, fonts, custom wallpapers, and panel/player-bar repositioning, plus optional `<script>` blocks that react to album colors or time of day. Save your file and watch Mystify reload live. |
| [**App Architecture & Contributing**](docs/app.md) | Workspace crate map (`mystify`, `mystify-core`, `mystify-player`, `mystify-audio`, `rust-glass`), state and playback architecture, build/test commands, adding translations across all 12 languages, and crash/debug diagnostics. |

Browse the documentation index in [`docs/`](docs/README.md) or explore starter scripts in [`crates/mystify/src/extensions/examples`](crates/mystify/src/extensions/examples).

---

## Build from Source

All source builds require **[Rust](https://rustup.rs) 1.90 or newer**.

### Windows

Install the **Visual Studio C++ Build Tools** alongside Rust, then build:

```bash
git clone https://github.com/Angelydapeely56/Mystify.git
cd Mystify
cargo build --locked --release -p mystify
```

Cargo outputs the binary to `target/release/Mystify.exe`.

### Linux, macOS & Mobile (Android / iOS)

> [!NOTE]
> **Platform support:** Official prebuilt releases are **Windows-only**, and we aren't planning official releases for other operating systems right now. Mystify is still evolving and our focus is getting performance and features rock-solid on Windows first. I'm a high school student and don't have macOS hardware to test on, and maintaining official Linux packages across different NVIDIA/Vulkan driver setups adds extra overhead. That said, you're always welcome to clone the repo, build and tweak Mystify locally on Linux or macOS, and open issues or pull requests.
>
> **Android & iOS:** A mobile version is not planned anytime soon. Between desktop being the priority, the mobile UI/background-audio work required, and stricter Google Android sideloading / developer verification rules (plus Apple's App Store and signing restrictions), Mystify is staying desktop-only for the foreseeable future.

<details>
<summary><b>Linux build steps (Ubuntu/Debian, Fedora, Arch)</b></summary>

Requires Rust 1.90+, a C compiler, a working Vulkan driver (`vulkaninfo`), and audio/SSL/D-Bus/windowing development headers:

```bash
# Ubuntu / Debian
sudo apt install build-essential pkg-config libasound2-dev libpulse-dev libssl-dev libdbus-1-dev libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev

# Fedora
sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel pulseaudio-libs-devel openssl-devel dbus-devel libxkbcommon-devel wayland-devel libX11-devel libxcb-devel

# Arch Linux
sudo pacman -S base-devel pkgconf alsa-lib libpulse openssl dbus libxkbcommon wayland libx11 libxcb
```

Clone and run:

```bash
git clone https://github.com/Angelydapeely56/Mystify.git
cd Mystify
cargo run --locked --release -p mystify
```

If Wayland misbehaves on your GPU driver, try launching with `WINIT_UNIX_BACKEND=x11`.

</details>

<details>
<summary><b>macOS build steps & running tests</b></summary>

Install Xcode Command Line Tools (`xcode-select --install`) and Rust 1.90+, then:

```bash
git clone https://github.com/Angelydapeely56/Mystify.git
cd Mystify
cargo run --locked --release -p mystify
```

**Run the full test suite (all platforms):**

```bash
cargo test --locked --workspace
cargo test --locked --manifest-path vendor/rust-glass/Cargo.toml
```

</details>

---

## Feedback, Disclaimer & License

- **Bug reports & feature requests:** Search [GitHub Issues](https://github.com/Angelydapeely56/Mystify/issues) first before opening a new one. For bugs or crashes, open **Settings → System → About → Copy debug info** (collects system info, recent sanitized errors, and any crash summary without account, song, or file names). If Mystify crashed, click **Open logs folder** there and attach `last-crash.log` after reviewing it.
- **Independent project:** Mystify is an unofficial client and is not affiliated with, endorsed by, or sponsored by Spotify AB. Spotify and its logo are trademarks of their respective owners. Spotify's terms apply when using its service. All artists, songs, and album covers shown in screenshots are fictional placeholders.
- **License:** [MIT License](LICENSE). Bundled third-party resources with separate terms:
  - [PlayPlay resources](crates/mystify-core/src/playplay/data/NOTICE.md) (CC BY-NC-SA 4.0, non-commercial)
  - [Lyrics reading dictionaries](crates/mystify-core/src/readings/data/NOTICE.md)
  - [Google Cast sign-in](crates/mystify-core/src/cast/NOTICE.md) (MIT, adapted from Spotifast)
