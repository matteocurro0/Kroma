<p align="center">
  <a href="https://github.com/matteocurro0/Kroma">
    <img src="docs/brand/banner.svg" alt="Kroma: a fast, non-destructive RAW photo editor" width="720">
  </a>
</p>

<p align="center">
  <a href="https://github.com/matteocurro0/Kroma/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/matteocurro0/Kroma/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Platforms: Windows, Linux, Android" src="https://img.shields.io/badge/platforms-Windows%20%C2%B7%20Linux%20%C2%B7%20Android-0B0B0C?labelColor=0B0B0C&color=E5483B">
  <img alt="Licence: MIT or Apache-2.0" src="https://img.shields.io/badge/licence-MIT%20%2F%20Apache--2.0-0B0B0C?labelColor=0B0B0C&color=E9E7E3">
</p>

Kroma is a fast, non-destructive RAW photo editor for **Windows** (x64 and ARM64), **Linux**
(x64 and ARM64) and **Android**. Free and open source.

> **Status: early development, version 0.3.** Kroma opens, develops and exports RAW files, with
> smart masks, object removal and sky replacement that run on the device, and works on the same
> photos from a computer and a phone. Much is still missing: see the [roadmap](docs/ROADMAP.md).
> Packages are on the [releases page](https://github.com/matteocurro0/Kroma/releases).

<p align="center">
  <img src="docs/screenshots/app-desktop.png" alt="Kroma on desktop: the photo in its own zone, a glass panel with dials, and the photo's light around it" width="860">
</p>

## Design

Kroma follows its own design system, **Alone** ([docs/DESIGN.md](docs/DESIGN.md)):

- the photo sits in its own zone and no panel ever covers it;
- the space around it takes the photo's light; key **N** switches to neutral grey for colour-critical work;
- every numeric adjustment is a slider (*cursore*), with a coloured track where it helps;
- one active colour, the darkroom safelight red, marks what you are using.

Type is Manrope (UI), JetBrains Mono (numbers) and Krona One (the KROMA wordmark). Logo files
and colours are in [`docs/brand`](docs/brand).

## Principles

- **Your folders, no catalog.** Kroma opens folders as they are. Edits live in a small file
  next to each photo (`IMG_0001.CR3.kroma`); the original is never modified.
- **GPU first.** Every adjustment runs as a wgpu compute shader (Vulkan, DirectX 12, Metal),
  for a live preview at 60+ fps.
- **Same result everywhere.** A photo edited on the PC opens on the phone with identical
  edits. Each sidecar records the pipeline version it was made with.
- **Computer and phone together.** Pair them once, on the home network, with a code. Then keep a
  folder on the phone, as originals or as small RAWs, or open it straight from the computer,
  which develops the photos. Edits made on both sides merge; where both changed the same thing,
  you choose. The line is end-to-end encrypted and nothing goes through a server.

## Languages

English, 中文（简体）, हिन्दी, Español, Français, বাংলা, Português, chosen to reach the most
people (Ethnologue 2026), plus Italiano. Arabic and Urdu will follow once the UI toolkit supports
right-to-left layouts. Translation help is very welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Build

Requirements: Rust 1.95 or newer. On Linux, the libraries listed in
[`.github/workflows/ci.yml`](.github/workflows/ci.yml) (`LINUX_DEPS`).

```bash
cargo run --release -p kroma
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

Every push also builds all targets on GitHub Actions; the binaries and APK are attached to
each run as artifacts.

## Layout

| Path | What |
|---|---|
| `crates/kroma-color` | Colour spaces, matrices, transfer functions |
| `crates/kroma-edit` | Sidecar format: mergeable operation log, develop parameters |
| `crates/kroma-raw` | Decoding into linear images (RAW decoders to come) |
| `crates/kroma-gpu` | wgpu develop pipeline |
| `app` | Slint UI, desktop and Android entry points, translations |
| `prototype`, `prototype-hdr*` | Spikes that validated the stack (kept for reference) |
| `docs/FEATURES.md` | Feature plan (Italian, translation pending) |
| `docs/ROADMAP.md` | From foundations to 1.0 |
| `docs/DESIGN.md` | The Alone design system, as built |
| `docs/brand` | Logo, wordmark, banner (SVG) and social preview |

## Licence

Kroma is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

The UI uses [Slint](https://slint.dev) under its Royalty-free licence; the About dialog
carries the Slint attribution it requires. Parts of Kroma will build on
[LightCraft](https://github.com/storytold/lightcraft) and its `craft-libs` (MIT OR Apache-2.0);
their copyright notices are kept in the files that use them.
