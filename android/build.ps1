<#
.SYNOPSIS
Builds the Android app: the Rust program for arm64, then the APK around it.
.DESCRIPTION
Needs Rust with the target aarch64-linux-android, a JDK, and an Android SDK with an NDK in ANDROID_HOME.
See docs/android.md.
#>
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$target = 'aarch64-linux-android'
$sdk = $env:ANDROID_HOME
if (-not $sdk) { throw 'Set ANDROID_HOME to the folder of the Android SDK.' }
$ndk = Get-ChildItem (Join-Path $sdk 'ndk') -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1
if (-not $ndk) { throw 'The Android SDK has no NDK.' }
$bin = "$($ndk.FullName)\toolchains\llvm\prebuilt\windows-x86_64\bin".Replace('\', '/')

$env:CC_aarch64_linux_android = "$bin/clang.exe"
$env:CXX_aarch64_linux_android = "$bin/clang++.exe"
$env:AR_aarch64_linux_android = "$bin/llvm-ar.exe"
# C sources name the files they were built from, too.
$plain = @($HOME, $HOME.Replace('\', '/') | ForEach-Object { "-ffile-prefix-map=$_=home" }) -join ' '
$env:CFLAGS_aarch64_linux_android = "--target=${target}29 $plain"
$env:CXXFLAGS_aarch64_linux_android = "--target=${target}29 $plain"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$bin/clang.exe"
# New devices load memory in pages of 16 KB. The folders of whoever builds it are nobody's business.
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = @(
    "-Clink-arg=--target=${target}29", '-Clink-arg=-Wl,-z,max-page-size=16384'
    "--remap-path-prefix=$HOME\.cargo=cargo", "--remap-path-prefix=$repo=mystify", "--remap-path-prefix=$HOME=home"
) -join ' '
$env:CARGO_TARGET_DIR = Join-Path $repo 'target\android'

Push-Location $repo
try {
    # rquickjs has no bindings for Android. Those of Linux are the same, as they name nothing of the system.
    cargo fetch --locked
    if ($LASTEXITCODE) { throw 'cargo fetch failed' }
    Get-ChildItem "$HOME\.cargo\registry\src\*\rquickjs-sys-*\src\bindings" -Directory | ForEach-Object {
        Copy-Item (Join-Path $_.FullName 'aarch64-unknown-linux-gnu.rs') (Join-Path $_.FullName "$target.rs")
    }
    cargo build --locked --release --target $target -p mystify-android
    if ($LASTEXITCODE) { throw 'cargo build failed' }
    $libs = Join-Path $PSScriptRoot 'app\src\main\jniLibs\arm64-v8a'
    [void](New-Item -ItemType Directory -Force $libs)
    & "$bin/llvm-strip.exe" --strip-unneeded -o "$libs\libmystify_android.so" "$env:CARGO_TARGET_DIR\$target\release\libmystify_android.so"
    if ($LASTEXITCODE) { throw 'strip failed' }
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$libs\libmystify_android.so"))
    if ($text -match [regex]::Escape($HOME).Replace('\\', '[\\/]')) { throw 'The library names your user folder.' }
    & "$PSScriptRoot\gradlew.bat" -p $PSScriptRoot assembleRelease --console=plain -q
    if ($LASTEXITCODE) { throw 'gradle failed' }
    Get-Item "$PSScriptRoot\app\build\outputs\apk\release\*.apk" | Select-Object FullName, Length
} finally {
    Pop-Location
}
