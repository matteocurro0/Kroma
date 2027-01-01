# What changed

The newest first. Versions have four numbers: stable version, groups of features, single features,
fixes (see [CLAUDE.md](CLAUDE.md#versions)). The text under a version is that of its release.

## 0.4.1.0

**With a computer's folder open on the phone or tablet, the computer does the heavy work.** It already
developed the preview. Now it also does everything that uses a neural network, so nothing is locked
because of what the phone can do:

- AI noise reduction, with its progress and the picture getting better as it goes, in the loupe too
- blur by distance, smart masks, *Improve*, sky replacement, removing objects and passers-by, suggested
  crop, where the sun is, and settings or presets with masks pasted on other photos
- panoramas, HDR and the other merges; twice the size and *only the subject* on export

You can stop any of it from the phone. If the computer goes away Kroma says so, and the noise reduction
goes on by itself when it is back. **Both devices need this version.**

**The eraser can be used by hand.** Choose *Object*, and a touch takes the whole thing under it, or
*Brush*, and only what you paint goes, even with a single touch. Kroma remembers which. A short stroke
was taken for a touch, and grew into something else when you let go: now a stroke never takes more than
it covers. Painting from something just erased makes that area bigger, where before nothing happened.

**Opening photos is faster.** Kroma reads the photos next to the one you are looking at ahead of time, and
keeps the last ones: going from a RAW to the next, which took from one to three seconds on our test
computer, is usually immediate.

**Menus and windows blur what is behind them.** Settings, export and the others let the colours of the
photo through, and nothing you can make out: the photo showed sharp through them, above all on the phone
and on HDR screens. If you prefer them solid, turn off *Blur what is behind menus* in Settings > Appearance.

**No more thin borders** around panels, buttons, fields and controls. Lines stay only where they say
something: what is chosen, what has the keyboard, what you are holding.

Also changed:

- **The HDR switches show only where the screen can show HDR.** On Linux, when Kroma cannot tell, they
  stay.

Fixed:

- In the HDR window the see-through parts of the interface were paler than in the normal one.
- Thumbnails, prints, slideshow and comparison did not show what had been erased from a photo;
  thumbnails also missed the replaced sky and the layers.
- Smart masks could find something that had been erased.
- Photos added to the computer's folder did not appear on the phone until the folder was opened again.
- Opening photos one right after another could end up showing the wrong one.
- While distances were being measured, a blur around the middle of the photo flashed for a moment.
- On tablets, with a photo on the computer, some icons of the top bar stood on top of each other.
- Printing and comparing photos of a computer's folder used the small copy; now the computer makes them.

**Known problems**

- All this was tried with two Kromas on one machine, not yet between two real devices.
- Neural noise reduction on a whole RAW and the finest RAW detail, asked from the phone, start on the
  computer but were never let finish: our test computer has no graphics card.
- *People* skips the folders opened from a computer without copying them. Search and map see only the
  photos opened at least once.
- Whether a screen is HDR was checked only by telling Kroma so, not on HDR screens of Windows or Android.
- What 0.4.0.0 says about neural networks on real graphics cards and NPUs still holds.

## 0.4.0.0

**Background blur as a lens makes it.** Kroma works out how far everything in the photo is, on your
device, and blurs by distance.

- **Tap what should be in focus.** The blur grows before and behind it, and nothing spills over what is
  sharp. A graph shows how the photo is spread in depth: drag its edges to choose what stays sharp.
- **The lights out of focus have a shape:** round, blades of five, six or eight, ring, oval. Choose how
  bright they are, their edge, and how they close towards the corners.
- A brush puts things in focus or out of it where the map is wrong.

**AI noise reduction for every photo.** It worked only on RAWs from common sensors. Now it also cleans
JPEG, TIFF and Fujifilm's RAWs (72 MB, downloaded once when you ask). The middle of the photo is done
first and shown while the rest follows, with the time left.

**A better eraser.** A thing goes away with its shadow, unless you turn that off, and what fills its place
no longer has colours that are not around it. Passers-by are found further away, and all of them go: it
used to stop at twelve.

Also new:

- **Masks by distance:** touch the photo to take what is between two distances.
- **Stars on the lights,** with 4 to 18 points, their length and their turn.
- **A vectorscope** next to the histogram, on the computer.
- **Only the subject, on a transparent background,** when you export PNG, TIFF or WebP.
- **The NPU of Snapdragon X laptops** with Windows, with Qualcomm's libraries (62 MB, from
  *Settings > Neural networks*).

Fixed:

- Turning a photo by 90° left its masks, spots and layers where they were. They now turn with it.

**Known problems**

- **Nothing that uses neural networks was tried on a real graphics card or NPU yet,** only on simulated
  ones. Without a graphics card AI noise reduction is slow: 16 minutes for a whole 26-megapixel photo on
  our test computer.
- AI noise reduction for JPEG, TIFF and Fujifilm runs on the graphics card or the CPU, not on the NPU:
  making it ready there takes more memory than a phone has.
- The best AI noise reduction for common RAWs (Canon, Nikon, Sony) is slower still, and was never let
  finish on a whole photo. The same goes for twice the size on export and *Finest detail*.
- The eraser still makes things up behind large objects in front of a wall or a pavement, and leaves
  their reflections. Dense crowds were not tried.
- Photos blurred with an earlier version may look a little different.
- What 0.3.1.0 says about Android phones closing the app, and 0.3.0.0 about sync, remote folders, Windows
  and printed PDFs, still holds.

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
