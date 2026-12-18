# Design: "Alone"

Kroma's visual language is the **Alone** design system. Its full reference (brand book, tokens, component guidelines and live previews, logo files) is the Kroma design system on claude.ai; the explorations that led to it are on the "Kroma – 10 direzioni di design" canvas.

The direction, in short:
- the photo sits in its own zone and no panel ever covers it;
- the space around it takes the photo's light (the halo): the photo enlarged, blurred and darkened; key **N** switches to neutral grey for colour-critical work;
- tools live on glass panels over the halo;
- every numeric adjustment is a dial (*ghiera*) with an engraved scale;
- one active colour, the darkroom safelight red, marks what you are using.

## In the code

| File | What |
| --- | --- |
| `app/ui/tema.slint` | The tokens, as the `Tema` global. Names match the design system's `tokens.json`. |
| `app/ui/componenti/ghiera.slint` | The dial: vertical drag (Shift = fine), wheel, double-click reset, arrows, accessible slider. |
| `app/ui/componenti/vetro.slint` | Glass panel, buttons, key chip, precision ruler. |
| `app/ui/componenti/marchio.slint` | The KROMA wordmark (Krona One, ring and red dot in place of the O). |
| `app/ui/componenti/mezzaluna.slint` | The phone's half-dial: drag sideways, snaps to ticks, double-tap resets. |
| `app/ui/impostazioni.slint` | The Settings page (language, background around the photo, diagnostics, about), saved by `app/src/settings.rs`. |
| `app/ui/fonts/` | Manrope, JetBrains Mono, Krona One, Noto Sans Devanagari and Bengali, all under the SIL Open Font Licence (`OFL-*.txt`). |
| `crates/kroma-gpu/src/halo.rs` | The halo, computed on the GPU once per edit: blurred photo or dominant colours. |
| `docs/brand/` | Logo files: `icon.svg`, `wordmark.svg` (light ink) and `wordmark-dark.svg` (for light backgrounds), `banner.svg`, and `social-preview.png` (1280×640, for the repository's social preview). Letters are outlined from Krona One, so they look the same everywhere. Colours: ink `#E9E7E3`, safelight red `#E5483B`, background `#0B0B0C`. |
| `app/icons/`, `app/kroma.rc`, `app/android/res/`, `packaging/` | App icon (PNG sizes, Windows .ico + exe resource), Android adaptive icon, name and theme, Linux .desktop/AppImage and Windows installer. |

## Motion and haptics

- Every animation takes its duration from `Tema` (`d-rapida` 140 ms for colours, `d-media` 280 ms and `d-lenta` 460 ms for movement); **Reduce motion** in the settings sets them all to 0.
- Positions and sizes move on springs (`spring(…)`): panel, sheet, settings, segmented indicator, switch knob, dial return and half-dial snap. Controls shrink slightly under the finger and spring back.
- Dials follow the finger directly while dragged (no lag) and spring only on jumps (reset, keys, snap).
- Haptics (`Aptica.vibra`, Android only, `app/src/aptica.rs` → `View.performHapticFeedback`): a light tick per scale tick (throttled to one per 30 ms), a firmer one on round values, a reject at the ends of a scale, confirm on reset, toggle on/off for switches, a click for taps. They follow the phone's touch-feedback setting and can be turned off in Kroma's settings.
- Desktop: tooltips with shortcuts after 0.5 s hover; keys Escape, Ctrl+comma (settings), N (neutral), P (panel). Android: Back closes the settings, the drop-down list and unfolds the sheet.

Notes:
- Filled red buttons use `rosso-pieno` (#D63F33): white text on the brighter `rosso` (#E5483B) is only 3.95:1.
- Slint falls back only to system fonts, never to bundled ones: Hindi and Bengali therefore switch the whole UI font to the bundled Noto family (`i18n::ui_font`). Chinese relies on the system's CJK font.
- The halo is a 96-pixel-wide image computed on the GPU (`kroma-gpu` `HaloPipeline`) after each develop pass and stretched by the UI; it is not recomputed on frames where nothing changed. The background around the photo is a user setting: blurred halo, dominant colours or neutral grey, with key N for a moment of neutral.
- On Android the app is drawn edge to edge; `Window.safe-area-insets` (status bar, cutout, navigation bar) keeps every control out of them. `KROMA_SAFE_AREA=top,bottom,left,right` simulates insets on desktop.
- `FocusScope`s that sit beside a `TouchArea` are zero-sized: a full-size scope on top swallowed the clicks.
- Still open: the full icon set, light theme (not planned for now).
