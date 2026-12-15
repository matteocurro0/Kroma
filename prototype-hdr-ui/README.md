# Kroma HDR UI spike (HDR stage 2)

Stage 1 (`prototype-hdr`) showed that the GPU can present HDR on the test devices, with
BT.2100 PQ as the one mode common to all of them. Slint 1.19 itself only presents 8-bit SDR,
so this spike checks the workaround Kroma would use:

1. Kroma owns the window (winit) and the HDR surface, through a **custom Slint platform**.
2. Slint renders the UI into an offscreen `Rgba8Unorm` texture with its public
   `render_to_texture`: FemtoVG on desktop, Skia on Android (the FemtoVG module is not
   available to custom platforms on Android).
3. `src/compose.wgsl` draws the linear HDR photo, composites the UI over it at SDR white, and
   encodes for the surface: PQ (HDR10), scRGB or SDR. Photo highlights roll off towards the
   display's headroom (reported on Windows; 4× assumed elsewhere).

Input is translated from winit to Slint by hand: mouse, wheel, touch, keyboard, and IME
commits. The on-screen keyboard on Android is requested when the text field gains focus
(`keyboard-wanted` callback), because Slint's own input-method requests are internal API.

## What to check

- In an HDR mode, the sun and bright sky go clearly brighter than the white UI text, while
  the panel and text look like normal SDR UI. "Next output mode" switches to SDR to compare.
- The exposure slider follows the finger or mouse smoothly.
- Typing in the text field works, including Android's on-screen keyboard.

## Checked here (Linux, Xvfb, software Vulkan, SDR only)

UI rendering into the texture, compositing, slider drag, focus, and typing with Backspace all
work. HDR output and Android input can only be checked on real devices.

`KROMA_DEBUG_INPUT=1` prints every key and IME event to stderr.
