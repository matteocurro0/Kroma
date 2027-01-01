# Kroma's changes to lightcraft-gpu

Source: https://github.com/storytold/lightcraft, `crates/gpu`, rev
`c14ac339475058fb1df3d1afd7d523d8379b42a8` (MIT OR Apache-2.0). Only `src/` is copied.

1. **HDR previews stay on the GPU.** `render_display` of an `OutputDepth::F32Hdr` request on the
   window's device returns `Output::Display` with `DisplayFrame::hdr`, an `Rgba16Float` texture
   (linear, values above 1 kept), beside the usual 8-bit one. Before, every float render was read
   back to memory. (`render.rs`: `to_texture_deep`; `wgsl/present.wgsl`: `deep_srgb8`, `deep_f16`.)
2. **`LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` also applies to the window's device**, so the path that
   real graphics cards take can be tested on machines without one. (`lib.rs`)
3. **The mask overlay is a texture of its own.** With `display`, an `Overlay::Mask` no longer forces a
   readback: the photo comes back untouched and `DisplayFrame::veil` holds the mask's colour with
   the mask in its alpha. (`render.rs`: `veil`; `wgsl/present.wgsl`: `veil`.)
4. **The brush is evaluated tile by tile** (`wgsl/mask.wgsl`: `brush`), so a pixel goes through the
   dabs near it and not all of them, and up to 32768 dabs stay on the GPU (4096 before).
5. **Light in the air** (`DevelopSettings::atmosphere` of Kroma's `lightcraft-develop`): glow,
   golden hour and sun rays, in scene-linear light before the spatial planes. The light spreads
   from a small render of the whole photo, kept between renders. (`render.rs`: `atmosphere`;
   `wgsl/aria.wgsl`.) The CPU renderer leaves it out.
6. **The kernels are built from a pipeline cache** the app keeps on disk (`ctx.rs`:
   `set_window_cache`): on Android nobody else keeps them, and they were compiled at every start.
7. **Exposure reaches white in SDR** (`wgsl/finish.wgsl`: `WHITE_STOPS`), as in Kroma's
   `lightcraft-pipeline`: the two must stay in step.
8. **Finer controls** (`wgsl/finish.wgsl`: `guard_halo`, `zones_delta`, `harmonize`, the photo-wide
   moiré), as `refine.rs` of Kroma's `lightcraft-pipeline`: the two must stay in step.
9. **`window_device()`** gives the device renders run on to Kroma's own passes. (`lib.rs`)
10. **Any convolutional network** (`rete.rs`, `wgsl/rete.wgsl`) on the device of the denoiser, for
    Kroma's own networks. `nn.rs` lends it how large layers are split between submissions
    (`conv_pieces`, `submissions`, `WORK_PER_SUBMIT`), and takes a software adapter when it is
    allowed, as the renderer does.
11. **Blur by depth** (`render.rs`: `bokeh`; `wgsl/bokeh.wgsl`), as `bokeh.rs` of Kroma's
    `lightcraft-pipeline`: the two must stay in step.
12. **Masks by distance** (`wgsl/mask.wgsl`, kind 4), as in Kroma's `lightcraft-pipeline`: the two
    must stay in step.
13. **Stars on the lights** (`render.rs`: `lights`; `wgsl/aria.wgsl`: `aria_stars`): the small bright
    lights are found on the small copy of the whole photo, the stars drawn at the size asked for. The
    CPU renderer leaves them out, like the rest of the light in the air.
