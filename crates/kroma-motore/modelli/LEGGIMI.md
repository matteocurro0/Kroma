# Models

What `src/intelligenti.rs` runs, on the device: no photo leaves it. The weights are kept in half
precision (`profondita.onnx`: in 8 bits, each filter with its own scale; `oggetti.onnx`: as published); the
networks calculate what the published ones do. Two are written differently, or NPUs got them wrong
or needed over a minute to make them ready: `profondita.onnx` and `oggetti.onnx` went from ONNX
opset 21 and 11 to 17 (the first with its GELUs spelled out), and `oggetti.onnx` shuffles its channels in four dimensions instead of five
and no longer lists its weights as inputs.

Where they run is in `src/acceleratore.rs`.

| File | What it does | From | Licence |
|---|---|---|---|
| `soggetto.onnx` | the photo's subject | U²-Net (small), Xuebin Qin and others, <https://github.com/xuebinqin/U-2-Net> | Apache-2.0 |
| `tocco.onnx` | the object under a touch | MediaPipe MagicTouch, Google | Apache-2.0 |
| `persone.onnx` | hair, skin, clothes | MediaPipe SelfieMulticlass 256×256, Google | Apache-2.0 |
| `profondita.onnx` | how near everything is | Depth Anything V2 Small, Lihe Yang and others, <https://github.com/DepthAnything/Depth-Anything-V2> (the Small model only: the larger ones are not free for every use), from the ONNX export of Qualcomm AI Hub Models | Apache-2.0 |
| `cancella.onnx` | what was behind something erased | MI-GAN 512 (Places2), Picsart AI Research, <https://github.com/Picsart-AI-Research/MI-GAN>, from the traced model of <https://github.com/Sanster/models/releases/tag/migan> | MIT |
| `oggetti.onnx` | people passing by (`src/intelligenti/passanti.rs`) | NanoDet-Plus-m 416, RangiLyu, <https://github.com/RangiLyu/nanodet>, from OpenCV Zoo, <https://github.com/opencv/opencv_zoo> | Apache-2.0 |
| `volto.onnx` | the points of a face | MediaPipe Face Mesh V2, Google | Apache-2.0 |
| `grana.senza` | a noisy picture cleaned (`src/grana.rs`; without its weights, which the app downloads from the authors' release; made by `tools/grana_onnx.py`) | SCUNet (real, PSNR), Kai Zhang and others, <https://github.com/cszn/SCUNet> | Apache-2.0 |
| `doppia.f16` | a picture twice as large (`src/reti.rs`; only the weights, layer after layer) | DPSR ×2, Kai Zhang and others, <https://github.com/cszn/KAIR> | MIT |

The sky has no model: it is found by calculation.
