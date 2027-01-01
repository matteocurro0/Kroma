<p align="center">
  <a href="https://github.com/matteocurro0/Kroma">
    <img src="docs/brand/banner.svg" alt="Kroma: a fast, non-destructive RAW photo editor" width="720">
  </a>
</p>

<p align="center">
  <a href="https://github.com/matteocurro0/Kroma/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/matteocurro0/kroma?label=release&labelColor=0B0B0C&color=E5483B"></a>
  <a href="https://github.com/matteocurro0/Kroma/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/matteocurro0/Kroma/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Platforms: Windows, Linux, Android" src="https://img.shields.io/badge/platforms-Windows%20%C2%B7%20Linux%20%C2%B7%20Android-0B0B0C?labelColor=0B0B0C&color=E5483B">
  <img alt="Licence: MIT or Apache-2.0" src="https://img.shields.io/badge/licence-MIT%20%2F%20Apache--2.0-0B0B0C?labelColor=0B0B0C&color=E9E7E3">
</p>

<h3 align="center">Develop your RAW photos on the computer, on the phone, or on both at once.</h3>

<p align="center">
  Free and open source, for <b>Windows</b>, <b>Linux</b> and <b>Android</b>.<br>
  No account, no subscription, no catalog, no cloud.
</p>

<p align="center">
  <a href="https://github.com/matteocurro0/kroma/releases/latest"><b>Download</b></a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="CHANGELOG.md">What changed</a> ·
  <a href="docs/ROADMAP.md">Roadmap</a> ·
  <a href="#build">Build it</a>
</p>

<p align="center">
  <img src="docs/screenshots/hero.webp" alt="A cup of coffee in Kroma on a computer and on a phone: the table behind it is out of focus, as with a fast lens" width="900">
</p>

## New in 0.4: blur, noise and shadows

- **Background blur as a lens makes it.** Kroma works out how far everything is, and blurs by distance.
  Tap what should be in focus, drag how much depth stays sharp, choose the shape of the lights.
- **AI noise reduction for every photo:** RAWs from any sensor, and JPEG and TIFF too. The middle of the
  photo is ready first, the rest follows.
- **An eraser that takes the shadow too,** and passers-by even when they are far away.
- **Masks by distance,** stars on the lights, a vectorscope, and the subject alone on a transparent
  background.

[Everything that changed](CHANGELOG.md).

## Computer and phone together

<img src="docs/screenshots/devices.webp" alt="The Devices page on the phone: open a folder from the computer, keep it as reduced RAWs, or keep the originals" width="270" align="right">

- **Pair once.** Point the phone at a QR code, or compare six digits. Kroma finds your devices on the
  home network by itself.
- **Edit from the phone, develop on the computer.** Open a computer's folder without copying it: the
  computer does the work and the phone shows it live.
- **Or keep folders in sync.** Choose which ones, as originals or as small RAWs you can still develop.
  Work with the computer off: the edits travel when the two meet again.
- **No edit is lost.** Changes to different things merge by themselves. If both devices changed the same
  thing you choose, value by value, looking at the photo, or keep both.
- **Between your devices only.** The line is end-to-end encrypted, on your home network, with no server.

<br clear="both">

## What it does

### Develop

- **RAW from most cameras** (CR2, CR3, NEF, ARW, RAF, DNG, ORF, RW2, PEF…), and JPEG, HEIC, AVIF,
  JPEG XL, TIFF, PNG and WebP. Each adjustment runs on the graphics card, as you move it.
- **Light, colour, curves, colour mixer, grading, harmony, calibration**, dynamic range in three zones,
  22 colour profiles, and your own `.dcp` and `.cube`.
- **HDR** on HDR screens, and HDR export.
- **Detail:** sharpening without halos, noise reduction on the RAW itself, moiré, lens profiles,
  perspective.
- **Your style:** presets that adapt to each photo, Lightroom presets, the look of a reference photo, or
  a style learnt from the photos you have already developed.

### Smart tools, on your device

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/mask.webp" alt="A sky mask found by Kroma, shown in red"></td>
    <td width="50%"><img src="docs/screenshots/sky.webp" alt="The same photo with a sunrise sky; the light on the road follows it"></td>
  </tr>
  <tr>
    <td><b>Masks in one tap:</b> subject, sky, background, objects, people and their features, or what is between two distances. Or draw them.</td>
    <td><b>A new sky,</b> and the light of the scene follows it. The road is lit by the sunrise too.</td>
  </tr>
</table>

- **Blur the background by distance,** with the focus where you tap and six shapes for the lights.
- **Erase** objects with their shadow, passers-by, spots and dust.
- **Enhance** sky, subject, skin, eyes, lips, teeth and hair, with one control each.
- **Atmosphere:** fog that grows with distance, sun rays, stars on the lights, golden hour, layers with
  blending.
- **AI noise reduction on any photo, finer RAW detail, and twice the size on export.** Slow without a
  graphics card, for the photos that deserve it.

Photos are never sent anywhere: the networks run on your device, on the fastest part of it. That is the
phone's or the Snapdragon X laptop's NPU, the CUDA and Tensor cores of an NVIDIA RTX card (30 series and later), or any other graphics
card through Direct3D 12 or Vulkan. Kroma checks each against the CPU before trusting it, and
*Settings > Neural networks* shows how they did. The largest networks, and the libraries of Qualcomm and
NVIDIA, are downloaded once, when you ask for them.

### Organise

- **Your folders, as they are.** Stars, flags, colours, collections, piles, virtual copies, search, and an
  assistant that finds closed eyes and blurred shots in a series.
- **A map without internet**, with GPS tracks, and **people** recognised on the device.
- **Import** with a checked backup copy, watched folders, batch rename, keywords, and `.xmp` files shared
  with Lightroom.

### Combine and export

- **HDR merge, panorama, focus stacking**, and passers-by removed from a series of shots.
- **JPEG, PNG, TIFF, AVIF, JPEG XL, WebP, PSD, DNG**, with presets and a queue; contact sheets and prints
  as PDF.
- **The subject alone** on a transparent background (PNG, TIFF, WebP).

### Made to be used

- **The photo has its own place** and no panel ever covers it. The space around takes its light; press
  **N** for neutral grey.
- **Every group has the control that suits it**, and any control goes back to its default on a double
  click or tap.
- **The original is never touched.** Edits are in a small file beside each photo (`IMG_0001.CR3.kroma`),
  with their whole history.
- **Eight languages:** English, 中文（简体）, हिन्दी, Español, Français, বাংলা, Português, Italiano.

## Download

From the [latest release](https://github.com/matteocurro0/kroma/releases/latest):

| Your device | File that ends with |
|---|---|
| Windows 64-bit | `windows-x64-setup.exe` |
| Windows on ARM | `windows-arm64-setup.exe` |
| Linux 64-bit | `linux-x86_64.AppImage` (`chmod +x`, then open it) |
| Linux on ARM | `linux-aarch64.AppImage` |
| Android 8 or later | `android-arm64.apk` |

Windows may warn you about an unknown publisher: the installer is not signed.

## How far along it is

Kroma is young. It is used and tested mostly on Linux and Android. What you should know today:

- **Neural networks on fast chips:** NPUs were tried on Qualcomm's simulator, not yet on a phone or a
  laptop, other graphics cards only on a simulated one, and NVIDIA's not at all. If they fail, Kroma goes
  back to the CPU.
- **Without a graphics card AI noise reduction takes minutes:** 16 for a whole 26-megapixel photo on our
  test computer. Its slower method for Canon, Nikon and Sony RAWs, twice the size on export and the finest
  RAW detail were never run on a whole photo.
- **On some Android phones the tools that use neural networks closed the app** up to 0.3.0. They run on
  another engine now, and we do not know yet whether that cured it: if it happens to you, open Kroma again, press *Share* in the notice and send the text in an
  [issue](https://github.com/matteocurro0/kroma/issues).
- **Computer and phone together** was tried with two Kromas on one machine, not yet on a real Wi-Fi.
- **Windows** has had little testing.

The [roadmap](docs/ROADMAP.md) (in Italian) goes line by line through what is there, what was tried, and
what is missing.

## Build

Requirements: Rust 1.95 or newer. On Linux, the libraries listed in
[`.github/workflows/ci.yml`](.github/workflows/ci.yml) (`LINUX_DEPS`).

```bash
cargo run --release -p kroma
```

To run the neural networks on the graphics card too, fetch their libraries first (`tools/librerie_reti.py`
lists the platforms):

```bash
python3 tools/librerie_reti.py linux-x86_64 target/librerie
```

```bash
KROMA_LIBRERIE=target/librerie cargo run --release -p kroma
```

Environment knobs: `KROMA_LANG` (for example `hi` or `zh_CN`), `KROMA_PREVIEW=WxH`,
`KROMA_WINDOW=WxH`, `KROMA_STRESS=1`. Without a GPU, set `SLINT_WGPU_CPU=1` and install a
software Vulkan driver (Mesa lavapipe).

### Android

Needs the Android SDK, NDK r30 and `cargo install cargo-apk2`:

```bash
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/30.0.16248370
export ANDROID_JAR=$ANDROID_HOME/platforms/android-35/android.jar
export CARGO_APK_RELEASE_KEYSTORE=$PWD/packaging/android/kroma.keystore
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=android
cd app && cargo apk2 build --release --lib
```

GitHub Actions builds every target at each push, and publishes a release by itself when the version
changes ([how](docs/RILASCIO.md), in Italian).

## Inside

| Path | What |
|---|---|
| `app` | The interface (Slint), desktop and Android, and the translations |
| `crates/kroma-motore` | The photo engine: opening, developing, masks, networks, export |
| `crates/kroma-rete` | The encrypted line between devices |
| `crates/kroma-gpu` | Shaders for the window, scopes and colour management |
| `crates/kroma-android`, `crates/kroma-aptica` | What only Android has; haptics |
| `vendor` | LightCraft crates with Kroma's changes |
| `docs` | [Design](docs/DESIGN.md), [roadmap](docs/ROADMAP.md), [releases](docs/RILASCIO.md), brand |

Help is welcome, translations above all: see [CONTRIBUTING.md](CONTRIBUTING.md) and the
[rules of the project](CLAUDE.md).

## Licence

Kroma is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

The UI uses [Slint](https://slint.dev) under its Royalty-free licence; the About dialog
carries the Slint attribution it requires. Photos are developed with
[LightCraft](https://github.com/storytold/lightcraft) and its `craft-libs` (MIT OR Apache-2.0);
see [NOTICE](NOTICE) for these and everything else Kroma uses.

The photos in the screenshots are CC0, from [raw.pixls.us](https://raw.pixls.us) and scikit-image.
