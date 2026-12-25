# Models

What `src/intelligenti.rs` runs, on the device: no photo leaves it. The weights are kept in half
precision; the networks are otherwise as published.

| File | What it does | From | Licence |
|---|---|---|---|
| `soggetto.onnx` | the photo's subject | U²-Net (small), Xuebin Qin and others, <https://github.com/xuebinqin/U-2-Net> | Apache-2.0 |
| `tocco.onnx` | the object under a touch | MediaPipe MagicTouch, Google | Apache-2.0 |
| `persone.onnx` | hair, skin, clothes | MediaPipe SelfieMulticlass 256×256, Google | Apache-2.0 |
| `volto.onnx` | the points of a face | MediaPipe Face Mesh V2, Google | Apache-2.0 |

The sky has no model: it is found by calculation.
