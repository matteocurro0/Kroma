#!/usr/bin/env python3
"""Fetches the libraries the neural networks run on (ONNX Runtime and what drives graphics cards
and NPUs), to go in the packages or to try them from the sources.

    tools/librerie_reti.py linux-x86_64|linux-aarch64|windows-x64|windows-arm64|android|android-x86_64 FOLDER

They are as published by who makes them, checked against the sums below. All MIT but D3D12Core.dll
(see NOTICE); their licences go in FOLDER too. Kroma runs without them as well, on the processor.
From the sources: KROMA_LIBRERIE=FOLDER cargo run -p kroma
"""

import hashlib
import io
import pathlib
import sys
import time
import urllib.request
import zipfile

PYPI = "https://files.pythonhosted.org/packages/"
MAVEN = "https://repo1.maven.org/maven2/"
# Archive: where, its SHA-256, and what to take: path in the archive -> name.
ORT_LICENZE = {"onnxruntime/LICENSE": "LICENSE-onnxruntime.txt",
               "onnxruntime/ThirdPartyNotices.txt": "ThirdPartyNotices-onnxruntime.txt"}


def grafica(*file):
    d = "onnxruntime_ep_webgpu-0.6.0.dist-info/licenses/ThirdPartyNotices.txt"
    v = {f"onnxruntime_ep_webgpu/{f}": f for f in file}
    return v | {d: "ThirdPartyNotices-webgpu.txt"}


ORT_LINUX = {"onnxruntime/capi/libonnxruntime.so.1.32.0": "libonnxruntime.so"} | ORT_LICENZE
ORT_WINDOWS = {"onnxruntime/capi/onnxruntime.dll": "onnxruntime.dll"} | ORT_LICENZE
GPU_LINUX = grafica("libonnxruntime_providers_webgpu.so")
GPU_WINDOWS = grafica("onnxruntime_providers_webgpu.dll", "dxcompiler.dll", "D3D12/D3D12Core.dll")


def android(abi, npu):
    v = [(MAVEN + "com/microsoft/onnxruntime/onnxruntime-android/1.32.0/onnxruntime-android-1.32.0.aar",
          "8e8dbb412ed4939675a157702f0c1e3621b436a645af7f7244536ac20bfad628",
          {f"jni/{abi}/libonnxruntime.so": f"{abi}/libonnxruntime.so"})]
    if npu:
        n = "libonnxruntime_providers_qnn.so"
        v.append((MAVEN + "com/qualcomm/qti/onnxruntime-android-qnn/2.9.0/onnxruntime-android-qnn-2.9.0.aar",
                  "a232f448629c0207532193d72d16640c6f46eb5712cc5cdcfb63681278b2133a",
                  {f"jni/{abi}/{n}": f"{abi}/{n}"}))
    return v


TUTTE = {
    "linux-x86_64": [
        (PYPI + "a3/81/55845186c20cba59f614991f4065dea148e48eeb9749893768c85ce64327/onnxruntime-1.32.0-cp312-cp312-manylinux_2_28_x86_64.whl",
         "99e1074c4b2197accd5073052a465361be17b89c093b8ffb6e6bd8f986c52df8", ORT_LINUX),
        (PYPI + "98/57/656e7b4071d754674fc9f749bcd9dc0229efc685b084ca71932a34d7cad4/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_x86_64.whl",
         "791d991f2779ae23cdd273d4689413e798080cfa4b736012ec53da8cd14a7c79", GPU_LINUX),
    ],
    "linux-aarch64": [
        (PYPI + "4a/8f/1e43fb994513c7c7a9c6965272ef89d963c1bd4080993a6267bf913701d1/onnxruntime-1.32.0-cp312-cp312-manylinux_2_28_aarch64.whl",
         "e36c187006e7a7c8b8d6d57f1a209dd63f52430dca6c282b177718ad6b841054", ORT_LINUX),
        (PYPI + "0b/03/9386f307447c5805774f8a870bd1eb0e853db0848a3213d419e17f6f113c/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_aarch64.whl",
         "974d8d2cdc280bdb962ef19a306e5bd98ed17bfdfd40c8f540010fb48283740a", GPU_LINUX),
    ],
    "windows-x64": [
        (PYPI + "a9/3e/27039badc39a1b01628b6b40b1ff1bf4a886e6dfb2f311c483606b7c86f7/onnxruntime-1.32.0-cp312-cp312-win_amd64.whl",
         "efe7456952c243a05a53d5b8732953625144642c2f3989094277f6217f0c0c40", ORT_WINDOWS),
        (PYPI + "0e/12/25312b2220bdf969a6cdc937e0faad9d6456cadbd602e88bced36f1011af/onnxruntime_ep_webgpu-0.6.0-py3-none-win_amd64.whl",
         "00853e242f74f4b9072e1620bce9222547c2f988265eb674b5749680c8d62fb9", GPU_WINDOWS),
    ],
    "windows-arm64": [
        (PYPI + "5d/e1/2ee4e15cebe7c2868e1d9ef391450db0951e6bbb2f01b2eb926722e19397/onnxruntime-1.32.0-cp312-cp312-win_arm64.whl",
         "64d394c69d561af3efd4d4f49dcac8f11d0ce135a20701c16d53b74056cd4cf8", ORT_WINDOWS),
        (PYPI + "22/bf/4633c7635bdc690ac881ac6a7ae56975721753aad3742d2b5a750d77575f/onnxruntime_ep_webgpu-0.6.0-py3-none-win_arm64.whl",
         "f7a32f04edd5cb9d2b43f60f64d6f186ac93f32029b066f243c04b6e4bac24a3", GPU_WINDOWS),
    ],
    "android": android("arm64-v8a", True),
    # For the emulator.
    "android-x86_64": android("x86_64", False),
}


def prendi(url):
    for attesa in (5, 20, 60, None):
        try:
            with urllib.request.urlopen(url, timeout=120) as r:
                return r.read()
        except OSError as e:
            if attesa is None:
                raise
            print(f"{url}: {e}; again in {attesa} s", file=sys.stderr)
            time.sleep(attesa)


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in TUTTE:
        sys.exit(__doc__)
    dove = pathlib.Path(sys.argv[2])
    for url, somma, file in TUTTE[sys.argv[1]]:
        b = prendi(url)
        if hashlib.sha256(b).hexdigest() != somma:
            sys.exit(f"{url}: not the file expected")
        with zipfile.ZipFile(io.BytesIO(b)) as z:
            for da, a in file.items():
                f = dove / a
                f.parent.mkdir(parents=True, exist_ok=True)
                f.write_bytes(z.read(da))
                print(f"{f}  {f.stat().st_size / 1e6:.1f} MB")


main()
