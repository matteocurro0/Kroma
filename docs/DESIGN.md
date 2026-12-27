# Design: "Alone"

Kroma's visual language is the **Alone** design system. Its full reference (brand book, tokens, component guidelines and live previews, logo files) is the Kroma design system on claude.ai; the explorations that led to it are on the "Kroma – 10 direzioni di design" canvas.

The direction, in short:
- the photo sits in its own zone and no panel ever covers it;
- the space around it takes the photo's light (the halo): the photo enlarged, blurred and darkened; key **N** switches to neutral grey for colour-critical work;
- tools live on glass panels over the halo;
- each group of adjustments has its own control, shaped after what it does (see below); a plain slider (*cursore*) is kept for the fine settings; any number can be typed;
- one active colour, the darkroom safelight red, marks what you are using.

## In the code

| File | What |
| --- | --- |
| `app/ui/tema.slint` | The tokens, as the `Tema` global. Names match the design system's `tokens.json`. |
| `app/ui/componenti/cursore.slint` | The slider: drag (Shift = fine), click the track, type the value, double-click resets, arrows; the finger moves it from where it is. |
| `app/ui/componenti/manopola.slint`, `valore.slint` | The knob, and the number that can be clicked and typed or moved with the arrows. |
| `app/ui/gruppi/` | One file per group of adjustments. `app/ui/dati.slint` holds what they share: the `Pannello` global that connects them to Rust. |
| `app/ui/componenti/vetro.slint` | Glass panel, buttons, key chip, scrolling area. |
| `app/ui/componenti/marchio.slint` | The KROMA wordmark (Krona One, ring and red dot in place of the O). |
| `app/ui/impostazioni.slint` | The Settings page: sections on the left (chips on top on a phone), choices shown by pictures of what they do; saved by `app/src/settings.rs`. |
| `app/ui/fonts/` | Manrope, JetBrains Mono, Krona One, Noto Sans Devanagari and Bengali, all under the SIL Open Font Licence (`OFL-*.txt`). |
| `crates/kroma-gpu/src/halo.rs` | The halo, computed on the GPU once per edit: blurred photo or dominant colours. |
| `docs/brand/` | Logo files: `icon.svg`, `wordmark.svg` (light ink) and `wordmark-dark.svg` (for light backgrounds), `banner.svg`, and `social-preview.png` (1280×640, for the repository's social preview). Letters are outlined from Krona One, so they look the same everywhere. Colours: ink `#E9E7E3`, safelight red `#E5483B`, background `#0B0B0C`. |
| `app/icons/`, `app/kroma.rc`, `app/android/res/`, `packaging/` | App icon (PNG sizes, Windows .ico + exe resource), Android adaptive icon, name and theme, Linux .desktop/AppImage and Windows installer. |

## The groups

| Group | Control |
| --- | --- |
| Light | Five faders over the tones they act on, from blacks to whites, and a knob for contrast. |
| White balance | A field, blue to amber and green to magenta, with a mark where the shot was; presets, Auto and an eyedropper. |
| Presence | A pentagon: one corner each for texture, clarity, dehaze, vibrance and saturation. |
| Tone curve | The curve over the histogram, with a strip per zone. |
| Colour mixer | Eight colours; a pad for hue and saturation, a column for luminance; the colour can be picked from the photo. |
| Detail | A loupe at 100 % inside two rings: sharpness outside, noise inside. Dragging the glass moves over the photo. |
| Lens | The lens in use, the profile, and a grid that bends the way the photo does; its corners darken or lighten. |
| Effects | The vignette on the photo itself, and a strip of grain. |

**Any control, double-clicked or double-tapped, goes back to its default.** It holds for every control there is and for every new one, on the desktop and on the phone:

- sliders, knobs, fields, rings and the shapes drawn on the photo; also the number beside them (a single click types it);
- switches and on/off chips; choices among a few (`Scelta.partenza`), format and paper included;
- stars, flag and colour label (nothing), except while *Next photo after each mark* is on: there the second press belongs to the next photo;
- the crop box (the whole photo, with the angle and the shape it has), the point curve's points (an inner one goes, an end returns to its corner) and channels (straight again), a colour of the mixer or of the grading (all its values);
- things that hold no value do not reset: commands (undo, export), pages, folders, a stepper's + and −, and text fields, where a double click selects a word.

The default of a photo's adjustment is what the photo opened with, not zero. New controls take it from `Tocco.doppio` (`componenti/tocco.slint`: a TouchArea whose double press may land a fingertip apart, where Slint's `double-clicked` wants 10 px), `Chip.doppio`, `Tondo.doppio`, or `partenza` on `Scelta`, `Interruttore` and `RigaOpzione`. A double press always arrives after two single ones, so a reset sets the default outright rather than toggling.

On all the groups: Shift drags finely, a drag is caught by the starting value.

## Motion and haptics

- Every animation takes its duration from `Tema` (`d-rapida` 110 ms for colours, `d-media` 180 ms and `d-lenta` 260 ms for movement); **Reduce motion** in the settings sets them all to 0.
- Movements are short and settle without bouncing.
- Controls follow the finger directly while dragged (no lag) and glide on jumps (a click on the track, a typed value, reset, keys).
- Every group reacts the same way: the control under the pointer lights up, the one held grows or gives a little, its name and value light up while it is used, and parts that appear unfold (`Svela` in `gruppi/comune.slint`). An opening card scrolls itself into view.
- Haptics (`Aptica.vibra`, Android only, `app/src/aptica.rs` → `View.performHapticFeedback`): a light tick per scale tick (throttled to one per 30 ms), a firmer one on round values, a reject at the ends of a scale, confirm on reset, toggle on/off for switches, a click for taps. They follow the phone's touch-feedback setting and can be turned off in Kroma's settings.
- Desktop: tooltips with shortcuts after 0.5 s hover; keys Escape, Ctrl+comma (settings), N (neutral), P (panel). Android: Back closes the settings, the drop-down list and unfolds the sheet.

Notes:
- Android draws with Skia, which works behind wgpu's back. Two rules keep that safe while the develop worker uses the same GPU: every use of the Vulkan queue takes a lock (`kroma_gpu::istanza_ordinata`), and textures handed to Slint go through `trattenute::posa`, which keeps the replaced one until the GPU is done.
- Filled red buttons use `rosso-pieno` (#D63F33): white text on the brighter `rosso` (#E5483B) is only 3.95:1.
- Slint falls back only to system fonts, never to bundled ones: Hindi and Bengali therefore switch the whole UI font to the bundled Noto family (`i18n::ui_font`). Chinese relies on the system's CJK font.
- The halo is a 96-pixel-wide image computed on the GPU (`kroma-gpu` `HaloPipeline`) after each develop pass and stretched by the UI; it is not recomputed on frames where nothing changed. The background around the photo is a user setting: blurred halo, dominant colours or neutral grey, with key N for a moment of neutral.
- On Android the app is drawn edge to edge; `Window.safe-area-insets` (status bar, cutout, navigation bar) keeps every control out of them. `KROMA_SAFE_AREA=top,bottom,left,right` simulates insets on desktop.
- `FocusScope`s that sit beside a `TouchArea` are zero-sized: a full-size scope on top swallowed the clicks.
- Icons: one family, Phosphor (regular weight; the filled weight while something is on), as paths in `componenti/icone.slint`, drawn with `IconaPulsante` or `Icona`. Never glyphs of a font. While pressed, an icon hints at its action (undo leans left, export lifts, the gear turns).
- Still open: light theme (not planned for now).

## Layouts

Chosen by the shape of the window (`app.slint`), never by the device:

| Window | Bar | Tools |
| --- | --- | --- |
| Wide | on top, with the photo's marks in the middle | cards in a column on the right |
| Wide and under 540 px high (a phone on its side) | down the left, so the photo keeps the height | one group at a time, on the right |
| Upright, from 640 px (a tablet) | on top | cards in two columns under the photo |
| Upright and narrower (a phone) | on top, without a glass; the photo runs from edge to edge | a sheet with three heights: only its row, one group, tall |

On a phone every group fits whole in the sheet at its middle height: its main control takes the height left (`spazio`), and a group with more controls than fit shows them in pages (`Pagine`), whose tabs carry their value. Nothing there may ask to pull the sheet up; only the presets scroll. Resetting the group is the eraser at the end of the row of tools.

A photo as wide as the window leaves room under it: the sheet (or the tablet's cards) takes it, and gives it back to an upright photo. A tap on the photo on a touch screen, or key F, leaves the photo alone. Nothing covers the photo: its marks are in the bar, or in the phone's row of tools. While cropping on a touch screen the frame keeps at least 24 px off the edges, where Android reads a swipe as "back". `KROMA_WINDOW`, `KROMA_SAFE_AREA` and `KROMA_ANDROID=1` show all of this on a computer.
