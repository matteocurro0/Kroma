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
| `app/ui/fonts/` | Manrope, JetBrains Mono, Krona One, all under the SIL Open Font Licence (`OFL-*.txt`). |

Notes:
- Filled red buttons use `rosso-pieno` (#D63F33): white text on the brighter `rosso` (#E5483B) is only 3.95:1.
- Hindi and Bengali text falls back to the system's Noto fonts; bundling Noto Sans Devanagari and Bengali is still to do.
- The halo is drawn by Slint for now (the preview image under a `backdrop-blur` layer). It is to move into a GPU pass computed once per edit from a 64 px version of the preview.
- Still open: halo (blurred photo) or dominant colours as the default, the full icon set, the phone half-dial (*mezzaluna*).
