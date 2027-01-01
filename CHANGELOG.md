# What changed

The newest first. Versions have four numbers: stable version, groups of features, single features,
fixes (see [CLAUDE.md](CLAUDE.md#versions)). The text under a version is that of its release.

## 0.3.1.0

**Neural networks on the fast part of your device.** Smart masks, object removal, faces, neural noise
reduction and twice the size no longer run only on the CPU.

- **Android:** the phone's NPU. On Snapdragon phones from the 8 Gen 1 on, *Settings > Neural networks*
  offers Qualcomm's own libraries (84 MB), which use it at its best; other phones use theirs through
  Android, or their graphics chip.
- **NVIDIA (RTX 30 series and later):** CUDA and the Tensor cores, through TensorRT for RTX (90 to
  152 MB, from the same page). It needs a recent driver.
- **Every other graphics card:** Direct3D 12 on Windows, Vulkan on Linux, with nothing to download.
- **Checked on your device.** The first time each network is used the CPU answers, and Kroma tries
  the faster chip meanwhile. It is used only if it gives the same answer, sooner. The new settings
  page shows what runs where and how long it takes, and lets you choose.
- **On the CPU too** the networks now run on ONNX Runtime, several times faster here than before.

**Known problems**

- The NPU was tried on Qualcomm's simulator, not on a phone. NVIDIA's cards, and Direct3D 12 on a
  Windows computer with a graphics card, were not tried at all.
  If something goes wrong Kroma goes back to the CPU; if the app closes, the next start leaves that
  chip alone for that network.
- **Some Android phones closed the app when a neural network was used.** The networks now run on
  another engine, which may have cured it, but nobody has confirmed it. If it happens to you, open
  Kroma again, press *Share* in the notice and send us the text in an
  [issue](https://github.com/matteocurro0/kroma/issues).
- The app is larger: 15 to 30 MB more to download.
- What 0.3.0.0 lists about sync, remote folders, Windows and printed PDFs still holds.

## 0.3.0.0

**Computer and phone together.** Pair them once and work on the same photos from both.

- **Pairing** with a QR code, or by comparing six digits. Kroma finds your devices on the home network
  by itself. The line is end-to-end encrypted and no server is involved.
- **Folders in sync.** Choose which folders to have on the phone, as originals or as small RAWs you can
  still develop fully. Edits, new photos and virtual copies travel both ways, including those made while
  the other device was off. When you stop, the edits go back to the computer and the copies are deleted.
- **Remote editing.** Open a computer's folder from the phone without copying it: the computer
  develops the photo and the phone shows it live.
- **Nothing is lost.** Changes to different things merge by themselves. Where both devices changed the
  same thing, you choose value by value, looking at the photo, or keep both.

Also new since 0.2.1:

- **Library:** virtual copies, piles (also made from bursts), watched folders, capture time
  correction, an offline map with GPS tracks, and people found by face, on the device.
- **Develop:** your own style learnt from your photos, dynamic range in three zones, colour harmony,
  sharpening without halos, moiré, layers with blending, a mask from a line around a thing,
  passers-by erased with a touch.
- **Networks on your device:** RAW noise reduction, twice the size on export, finest RAW detail.
- **Colour:** the monitor's colour profile.
- **App:** light theme, shortcuts and panel arranged your way, a second window with just the photo,
  first steps, news of new versions.
- When Android closes Kroma, the next start says why and lets you share the report.

**Known problems**

- **On some Android phones, tools that use neural networks (object removal, smart masks, Enhance) can
  close the app.** The cause is not found yet. If it happens to you, open Kroma again, press *Share* in
  the notice and send us the text in an [issue](https://github.com/matteocurro0/kroma/issues).
- Computer and phone together was tried with two Kromas on one machine, not yet between two real
  devices on a real Wi-Fi.
- Sync goes on only while Kroma is open on both devices.
- In a folder opened remotely, search, map and people see only the photos already opened.
- Windows has had little testing.
- The fonts of printed PDFs have no Chinese, Hindi or Bengali yet, so file names in them are left out.
