# Kroma HDR probe

A throwaway spike, stage 1 of the HDR plan in `docs/FEATURES.md`. It answers one question:
**can this device show HDR through wgpu?** It does not use Slint, which today only renders
8-bit SDR (stage 2 will deal with that).

The probe:

1. asks the window surface which colour spaces it offers for each format and lists them on
   screen;
2. reads the display's HDR information (peak and SDR-white luminance, headroom), where the
   platform reports it;
3. picks the best HDR mode it can encode, in this order: scRGB linear (`ExtendedSrgbLinear`,
   `Rgba16Float`), HDR10 (`Bt2100Pq`), extended sRGB, HLG, with SDR as fallback;
4. draws neutral patches at 0.5×, 1×, 2×, 4×, 8× and 16× SDR reference white, plus a log ramp.
   The text is drawn at exactly 1×.

**How to read it:** if HDR works, the 2×–16× patches look clearly brighter than the white
text. If they look the same white as 1×, the mode is not showing HDR. Tap, click or press
space to try the next mode.

On Windows it uses DirectX 12 (set `WGPU_BACKEND=vulkan` to try Vulkan instead). Windows'
HDR switch (Settings → Display → Use HDR) must be on.

## Build

```bash
cargo run --release                                   # desktop
cargo build --release --target x86_64-pc-windows-gnu # Windows exe from Linux (needs mingw-w64)
cargo apk2 build --release --lib                      # Android, same env as the app README
```
