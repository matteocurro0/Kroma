# What changed

The newest first. Versions have four numbers: stable version, groups of features, single features,
fixes (see [CLAUDE.md](CLAUDE.md#versions)). The text under a version is that of its release.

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
