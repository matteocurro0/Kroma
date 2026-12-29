# Kroma's changes to lightcraft-pipeline

Source: https://github.com/storytold/lightcraft, `crates/pipeline`, rev
`c14ac339475058fb1df3d1afd7d523d8379b42a8` (MIT OR Apache-2.0). Only `src/` is copied.

1. **Exposure reaches white in SDR** (`finish.rs`: `overexposed`, `WHITE_STOPS`). The tone curves
   approach white without touching it and keep the hue, so at +5 a sky stayed blue. A pixel that
   Exposure (or a mask's) pushes past white now goes to white over two stops. Nothing changes at
   Exposure 0 or below, nor in HDR, and Highlights still brings the pixel back. The same operator
   is in `vendor/lightcraft-gpu/src/wgsl/finish.wgsl`.
2. **Finer controls** (`refine.rs`): moiré of the whole photo, sharpening kept from drawing halos,
   dynamic range in three zones, colour harmony. Called from `finish.rs`; `local.rs` asks for the
   planes they read. The same operators are in `finish.wgsl`.
