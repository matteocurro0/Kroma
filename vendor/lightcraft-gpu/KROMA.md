# Kroma's changes to lightcraft-gpu

Source: https://github.com/storytold/lightcraft, `crates/gpu`, rev
`c14ac339475058fb1df3d1afd7d523d8379b42a8` (MIT OR Apache-2.0). Only `src/` is copied.

1. **HDR previews stay on the GPU.** `render_display` of an `OutputDepth::F32Hdr` request on the
   window's device returns `Output::Display` with `DisplayFrame::hdr`, an `Rgba16Float` texture
   (linear, values above 1 kept), beside the usual 8-bit one. Before, every float render was read
   back to memory. (`render.rs`: `to_texture_deep`; `wgsl/present.wgsl`: `deep_srgb8`, `deep_f16`.)
2. **`LIGHTCRAFT_GPU_ALLOW_SOFTWARE=1` also applies to the window's device**, so the path that
   real graphics cards take can be tested on machines without one. (`lib.rs`)
