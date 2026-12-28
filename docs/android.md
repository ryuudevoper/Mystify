# Mystify on Android

The Android app is this app. `crates/mystify-android` builds the sources of `crates/mystify` as a library, and `android/` holds the little that Android wants in Java around it. A change to a page, the player, the lyrics or a translation is a change on both.

| Where | What |
|---|---|
| `crates/mystify/src/phone.rs` | Layout for narrow screens: tabs, the small player, panels as sheets |
| `crates/mystify/src/android.rs` | `android_main`, messages to and from the activity, media controls |
| `vendor/rust-glass/src/android.rs` | Keyboard, clipboard, links |
| `android/app/src/main/java` | Activity with the on-screen keyboard, the service that keeps playing, installing updates |

The two sides exchange small JSON objects through `Bridge.kt`.

## Build

Rust with `rustup target add aarch64-linux-android`, a JDK 17 or newer, and an Android SDK with an NDK whose folder is in `ANDROID_HOME`. Then:

```powershell
.\android\build.ps1
```

The APK is signed with the key named in `%USERPROFILE%\.android\mystify\key.properties` (`file`, `alias`, `password`), or with the debug key without one. Android installs an update only over an app with the same key.

## Look at the layout without a phone

```bash
MYSTIFY_FIXTURE=<folder with art/*.jpg> LAB_OUT=<folder> cargo test -p mystify --features lab everything_fits_a_phone -- --ignored
```

## Limits

- arm64 with Android 10 or newer and Vulkan.
- Swiping the app away from the recent apps ends the music.
- No mini player window, tray, global shortcuts, or folders of your own choice: local files come from the Music folder.
