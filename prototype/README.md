# Kroma prototype: wgpu develop pass shown zero-copy in a Slint UI

A throwaway spike. It answers one question before the real project starts:
can a GPU develop pipeline written with **wgpu** feed a **Slint** UI without any CPU copy,
fast enough for a 60+ fps live preview, on desktop and on Android, from one codebase?

![Landscape layout](docs/ui-landscape.png)

## What it does

- `src/develop.wgsl`: one compute pass over a scene-referred linear Rec.709 image. It applies
  white balance, exposure, highlights, shadows, contrast and saturation, then a filmic shoulder
  and the sRGB transfer curve, and writes an `Rgba8Unorm` texture.
- `src/scene.rs`: a synthetic linear test scene standing in for a decoded RAW. It has a sun at
  about 40× diffuse white, colour patches, a 12-stop grey ramp and fine detail.
- `src/app.rs`: runs the pass on **Slint's own wgpu device and queue** from the rendering
  notifier, and hands the output texture to the UI with `slint::Image::try_from(wgpu::Texture)`.
  The pass runs only when a slider changes, or on every frame in stress mode.
- `ui/app.slint`: the layout adapts to the window. Landscape puts the panel on the right;
  portrait (phones) puts it at the bottom. The panel open and close is animated, and every
  string goes through `@tr()` for gettext.

<img src="docs/ui-portrait.png" width="300" alt="Portrait layout">

## Findings

| Check | Result |
|---|---|
| Zero-copy texture into the Slint UI (desktop, femtovg on wgpu) | Works (screenshots above, Linux + Xvfb + lavapipe) |
| Adaptive layout, landscape and portrait | Works |
| Stress test: develop pass and UI frame each frame, software Vulkan on 4 CPU cores | 38 fps at 1500×1000, 53 fps at 960×640 |
| Kernel alone, software Vulkan (`--bench`) | 13 ms at 2 MP, 31 ms at 6 MP, 126 ms at 24 MP |
| Android arm64 APK (Skia on wgpu, NDK r30, minSdk 26) | Builds and signs; **not yet run on a device** |
| Windows x64 and ARM64 (`cargo check`) | Passes; not linked or run |
| Linux ARM64 | Needs an ARM sysroot for fontconfig; build it on a native ARM CI runner |

All timings above are on a **CPU** emulating Vulkan, so they are a floor, not a target.
A real GPU should be one to two orders of magnitude faster. Run `--bench` on your own machine
for real numbers.

Gotchas found along the way, which the real project must keep:

1. Slint's default wgpu device requests *downlevel* limits, with zero storage textures, so
   compute shaders cannot write. Pass `WGPUConfiguration::Automatic` with
   `device_required_limits = wgpu::Limits::default()`.
2. On Android, Slint's Skia renderer builds wgpu without the WGSL front end. Depend on
   `wgpu = { version = "30", default-features = false, features = ["wgsl"] }` so Cargo
   switches it on.
3. On Android, `BackendSelector::require_wgpu_30` must run after `slint::android::init`.
4. Slint's Android build script needs `ANDROID_JAR` to point at a platform `android.jar`
   when cargo-ndk or cargo-apk2 picks a platform that is not installed.
5. `unstable-wgpu-30` is, as named, unstable: it may change in any Slint minor release.
   Pin Slint with `~1.19` and move wgpu and Slint together.

## Run it

```bash
cargo run --release                                   # window
cargo run --release -- --bench 1920x1080 6000x4000    # kernel timing, headless
cargo run --release -- --dump out.png exposure=0.7 highlights=-1 shadows=0.6
```

Environment knobs: `KROMA_PREVIEW=WxH` (preview resolution), `KROMA_WINDOW=WxH`,
`KROMA_STRESS=1`. Without a GPU, use `SLINT_WGPU_CPU=1` and a software Vulkan driver.

Android (in the Kroma cloud environment, or with SDK and NDK r30 installed):

```bash
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/30.0.16248370
export ANDROID_JAR=$ANDROID_HOME/platforms/android-35/android.jar
export CARGO_APK_RELEASE_KEYSTORE=/path/outside/repo/dev.keystore
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=...
cargo apk2 build --release --lib
adb install target/release/apk/kroma-proto.apk
```

## Licence

MIT OR Apache-2.0. Slint is used under its Royalty-free licence, which requires showing the
`AboutSlint` widget or a Slint badge on the download page once the app is distributed.
