# Kroma's changes to lightcraft-develop

Source: https://github.com/storytold/lightcraft, `crates/develop`, rev
`c14ac339475058fb1df3d1afd7d523d8379b42a8` (MIT OR Apache-2.0). Only `src/` is copied.

1. **`DevelopSettings::atmosphere`** (`atmosphere.rs`): glow, golden hour and sun rays, rendered by
   Kroma's copy of `lightcraft-gpu`. Left out of the JSON while it is at rest, and part of the
   `Effects` settings group.
2. **`DevelopSettings::erase`** (`erase.rs`): things erased from the photo, filled by Kroma's engine
   before anything is rendered (`crates/kroma-motore/src/cancella.rs`). Left out of the JSON while
   there are none, and part of the `Spots` settings group.
3. **`DevelopSettings::sky`** (`sky.rs`): another sky, put in the photo by Kroma's engine before
   anything is rendered (`crates/kroma-motore/src/cielo.rs`). Left out of the JSON while it is the
   photo's own, and part of the `Effects` settings group.
4. **`DevelopSettings::refine`, `zones`, `harmony`** (`refine.rs`): moiré of the whole photo and
   sharpening without halos (`Detail` group), the dynamic range in three zones (`Light`), colour
   harmony (`ColorGrading`). Rendered by Kroma's `lightcraft-pipeline` and `lightcraft-gpu`; left out
   of the JSON at rest.
5. **`DevelopSettings::layers`** (`layer.rs`): pictures laid over the photo by Kroma's engine before
   anything is rendered (`crates/kroma-motore/src/livelli.rs`). Left out of the JSON while there are
   none, and part of the `Effects` settings group.
6. **`LensBlur::depth`, `iris`, `rim`, `cat_eye`** (`settings.rs`): a map of how near everything is,
   and the shape of the out-of-focus lights. With a map, `focal_distance` and `focal_range` (which
   upstream keeps for later) say what is sharp. Left out of the JSON at rest.
7. **`MaskShape::DepthRange`** (`settings.rs`): a mask that takes what is between two distances, on the
   same kind of map as the blur.
8. **`Atmosphere::stars`** and how they look (`atmosphere.rs`, `controls.rs`): stars on the lights.
