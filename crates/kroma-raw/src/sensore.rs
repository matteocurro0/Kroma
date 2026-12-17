//! The sensor image of a camera RAW file, ready for the GPU: black subtracted, scaled to the
//! white level, cropped to the camera's default crop, with its CFA pattern, as-shot white
//! balance and camera colour matrix. Demosaicing and colour conversion run on the GPU.

use crate::colore::{self, Mat3};
use rayon::prelude::*;

/// Where the camera matrix came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineColore {
    /// The file's own `ColorMatrix` (DNG).
    File,
    /// Kroma's table of camera matrices (from LightCraft).
    Tabella,
    /// No matrix known: a generic one, colours are approximate.
    Generica,
}

/// A camera's sensor data, normalised.
#[derive(Clone, Debug)]
pub struct SensorImage {
    /// Width after the default crop, before orientation.
    pub width: u32,
    /// Height after the default crop, before orientation.
    pub height: u32,
    /// 1: one sample per pixel through `cfa`; 3: already RGB (linear DNG, sRAW).
    pub canali: u32,
    /// `width × height × canali` samples, 0 = black, 1 = white (clip) level.
    pub dati: Vec<f32>,
    /// Colour filter pattern anchored at pixel (0, 0) of `dati`: `cfa_w × cfa_h` indices,
    /// 0 red, 1 green, 2 blue. Empty when `canali` is 3.
    pub cfa: Vec<u8>,
    /// Width of the CFA pattern (2 for Bayer, 6 for X-Trans).
    pub cfa_w: u32,
    /// Height of the CFA pattern.
    pub cfa_h: u32,
    /// As-shot white-balance multipliers, green = 1.
    pub bilanciamento: [f32; 3],
    /// Linear Rec.709 ← white-balanced camera RGB.
    pub camera_a_709: [[f32; 3]; 3],
    /// Where the camera matrix came from.
    pub origine_colore: OrigineColore,
    /// EXIF orientation, 1–8.
    pub orientamento: u8,
    /// Exposure to add for a normal rendering (DNG `BaselineExposure`), in stops.
    pub esposizione_base: f32,
    /// Camera make and model as the file states them.
    pub fotocamera: String,
}

impl SensorImage {
    /// Bins the image so neither side exceeds `lato_max`, returning RGB (`canali` 3) at a
    /// whole fraction of the size; `None` when it already fits. Each output pixel averages
    /// every colour inside one block of photosites (2×2 for Bayer, 3×3 for X-Trans).
    #[must_use]
    pub fn ridotta(&self, lato_max: u32) -> Option<SensorImage> {
        let lato = self.width.max(self.height);
        if lato <= lato_max {
            return None;
        }
        let minimo = if self.canali == 3 {
            1
        } else {
            self.blocco_minimo()
        };
        let k = lato.div_ceil(lato_max.max(1)).max(minimo).div_ceil(minimo) * minimo;
        let (w, h) = (self.width / k, self.height / k);
        let (sw, canali) = (self.width as usize, self.canali as usize);
        let mut dati = vec![0.0f32; w as usize * h as usize * 3];
        dati.par_chunks_mut(w as usize * 3)
            .enumerate()
            .for_each(|(by, riga)| {
                for bx in 0..w as usize {
                    let mut somma = [0.0f32; 3];
                    let mut n = [0u32; 3];
                    for y in by * k as usize..(by + 1) * k as usize {
                        for x in bx * k as usize..(bx + 1) * k as usize {
                            let i = y * sw + x;
                            if canali == 3 {
                                for c in 0..3 {
                                    somma[c] += self.dati[i * 3 + c];
                                    n[c] += 1;
                                }
                            } else {
                                let c = usize::from(self.colore(x as u32, y as u32));
                                somma[c] += self.dati[i];
                                n[c] += 1;
                            }
                        }
                    }
                    for c in 0..3 {
                        riga[bx * 3 + c] = somma[c] / n[c].max(1) as f32;
                    }
                }
            });
        Some(SensorImage {
            width: w,
            height: h,
            canali: 3,
            dati,
            cfa: Vec::new(),
            cfa_w: 0,
            cfa_h: 0,
            ..self.clone_senza_dati()
        })
    }

    fn colore(&self, x: u32, y: u32) -> u8 {
        let (cw, ch) = (self.cfa_w.max(1), self.cfa_h.max(1));
        self.cfa
            .get(((y % ch) * cw + x % cw) as usize)
            .copied()
            .unwrap_or(1)
            .min(2)
    }

    /// The smallest square block that holds every colour of the pattern.
    fn blocco_minimo(&self) -> u32 {
        let periodo = self.cfa_w.max(self.cfa_h).max(1);
        (2..=periodo)
            .find(|&k| {
                periodo.is_multiple_of(k)
                    && (0..periodo / k).all(|oy| {
                        (0..periodo / k).all(|ox| {
                            let mut visti = [false; 3];
                            for y in 0..k {
                                for x in 0..k {
                                    visti[usize::from(self.colore(ox * k + x, oy * k + y))] = true;
                                }
                            }
                            visti == [true; 3]
                        })
                    })
            })
            .unwrap_or(periodo)
    }

    fn clone_senza_dati(&self) -> SensorImage {
        SensorImage {
            dati: Vec::new(),
            cfa: Vec::new(),
            fotocamera: self.fotocamera.clone(),
            ..*self
        }
    }
}

/// Why a RAW file could not be decoded.
#[derive(Debug)]
#[non_exhaustive]
pub enum ErroreRaw {
    /// Not a RAW file craft-raw recognises.
    NonRaw,
    /// A recognised format it cannot decode (for example compressed ORF).
    Formato(String),
    /// The file is damaged or truncated.
    Danneggiato(String),
}

impl std::fmt::Display for ErroreRaw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonRaw => f.write_str("not a camera RAW file"),
            Self::Formato(m) => write!(f, "unsupported RAW variant: {m}"),
            Self::Danneggiato(m) => write!(f, "damaged RAW file: {m}"),
        }
    }
}

impl std::error::Error for ErroreRaw {}

/// Whether `bytes` look like a camera RAW file.
#[must_use]
pub fn e_raw(bytes: &[u8]) -> bool {
    craft_raw::probe(bytes).is_some_and(craft_raw::RawFormat::is_supported)
}

/// Decodes a camera RAW file.
pub fn decodifica(bytes: &[u8]) -> Result<SensorImage, ErroreRaw> {
    if !e_raw(bytes) {
        return Err(ErroreRaw::NonRaw);
    }
    let raw = craft_raw::decode(bytes).map_err(|e| match e {
        craft_raw::RawError::Unsupported(m) => ErroreRaw::Formato(m.to_string()),
        other => ErroreRaw::Danneggiato(other.to_string()),
    })?;
    prepara(&raw)
}

fn prepara(raw: &craft_raw::RawImage) -> Result<SensorImage, ErroreRaw> {
    let cpp = raw.cpp.max(1);
    if cpp != 1 && cpp != 3 {
        return Err(ErroreRaw::Formato(format!("{cpp} samples per pixel")));
    }
    // The picture: default crop inside the active area, clipped to the data.
    let area = raw.active_area.clipped(raw.width, raw.height);
    let ritaglio = raw.crop.clipped(area.width, area.height);
    let (w, h) = if ritaglio.width > 0 && ritaglio.height > 0 {
        (ritaglio.width, ritaglio.height)
    } else {
        (area.width, area.height)
    };
    let (ox, oy) = if ritaglio.width > 0 && ritaglio.height > 0 {
        (area.x + ritaglio.x, area.y + ritaglio.y)
    } else {
        (area.x, area.y)
    };
    if w == 0 || h == 0 || raw.data.len() < raw.width * raw.height * cpp {
        return Err(ErroreRaw::Danneggiato("no image data".into()));
    }

    let bianco: Vec<f32> = (0..cpp)
        .map(|s| {
            raw.white
                .get(s)
                .or_else(|| raw.white.first())
                .copied()
                .unwrap_or(65535.0)
        })
        .collect();
    let mut dati = vec![0f32; w * h * cpp];
    dati.par_chunks_mut(w * cpp)
        .enumerate()
        .for_each(|(y, riga)| {
            let sy = oy + y;
            for x in 0..w {
                let sx = ox + x;
                for s in 0..cpp {
                    // Black is stated at active-area coordinates.
                    let nero = raw.black.at(sx - area.x, sy - area.y, s, cpp);
                    let v = raw.data.get((sy * raw.width + sx) * cpp + s);
                    let scala = (bianco[s] - nero).max(1.0);
                    riga[x * cpp + s] = ((v - nero) / scala).max(0.0);
                }
            }
        });

    let (cfa, cfa_w, cfa_h) = match (&raw.cfa, cpp) {
        (Some(c), 1) => {
            let c = c.shifted(ox, oy);
            let mut p = Vec::with_capacity(c.width * c.height);
            for y in 0..c.height {
                for x in 0..c.width {
                    p.push(c.color_at(x, y).min(2));
                }
            }
            (p, c.width as u32, c.height as u32)
        }
        (None, 1) => (vec![1], 1, 1), // monochrome: every sample is "green"
        _ => (Vec::new(), 0, 0),
    };

    let make = raw.camera.make.clone().unwrap_or_default();
    let model = raw.camera.model.clone().unwrap_or_default();
    let fotocamera = if model.to_uppercase().starts_with(
        &make
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_uppercase(),
    ) {
        model.clone()
    } else {
        format!("{make} {model}").trim().to_string()
    };

    // Camera matrix: the file's (DNG, prefer the D65 one), else the table, else generic.
    let dal_file = {
        let i = raw
            .color
            .illuminant
            .iter()
            .position(|&l| l == 21 || l == 20 || l == 23);
        i.and_then(|i| raw.color.color_matrix[i])
            .or(raw.color.color_matrix[1])
            .or(raw.color.color_matrix[0])
    };
    let (xyz_a_camera, origine): (Mat3, OrigineColore) = match dal_file {
        Some(m) => (m, OrigineColore::File),
        None => match colore::trova(raw.camera.make.as_deref(), &model) {
            Some(c) => (colore::matrice_d65(c), OrigineColore::Tabella),
            None => (GENERICA, OrigineColore::Generica),
        },
    };
    let (m709, origine) = match (cpp, colore::camera_a_709(&xyz_a_camera)) {
        // Linear RGB data (sRAW, LinearRaw DNG) is already in a standard space.
        (3, _) => (IDENTITA, origine),
        (_, Some(m)) => (m, origine),
        (_, None) => (
            colore::camera_a_709(&GENERICA).unwrap_or(IDENTITA),
            OrigineColore::Generica,
        ),
    };

    // As-shot white balance: maker notes, else the DNG neutral, else daylight from the matrix.
    let bilanciamento = raw
        .wb_multipliers
        .filter(|m| m.iter().all(|v| v.is_finite() && *v > 0.0))
        .map(|m| [m[0] / m[1], 1.0, m[2] / m[1]])
        .or_else(|| {
            raw.color
                .as_shot_neutral
                .filter(|n| n.iter().all(|v| *v > 0.0))
                .map(|n| [(n[1] / n[0]) as f32, 1.0, (n[1] / n[2]) as f32])
        })
        .unwrap_or_else(|| colore::moltiplicatori_d65(&xyz_a_camera).map(|v| v as f32));
    let bilanciamento = if cpp == 3 { [1.0; 3] } else { bilanciamento };

    Ok(SensorImage {
        width: w as u32,
        height: h as u32,
        canali: cpp as u32,
        dati,
        cfa,
        cfa_w,
        cfa_h,
        bilanciamento,
        camera_a_709: m709.map(|r| r.map(|v| v as f32)),
        origine_colore: origine,
        orientamento: raw.orientation.to_exif().clamp(1, 8) as u8,
        esposizione_base: raw.color.baseline_exposure as f32,
        fotocamera,
    })
}

const IDENTITA: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A plausible matrix for cameras with none known: the 200D's (a typical Bayer sensor).
const GENERICA: Mat3 = [
    [0.882798, -0.11491, -0.016841],
    [-0.443662, 1.31235, 0.491834],
    [-0.062151, 0.206192, 0.798346],
];

#[cfg(test)]
mod tests_riduzione {
    use super::*;

    /// A flat-colour mosaic: every photosite reads its own channel of `rgb`.
    fn mosaico(w: u32, h: u32, cfa: Vec<u8>, cfa_w: u32, rgb: [f32; 3]) -> SensorImage {
        let cfa_h = cfa.len() as u32 / cfa_w;
        let mut img = SensorImage {
            width: w,
            height: h,
            canali: 1,
            dati: Vec::new(),
            cfa,
            cfa_w,
            cfa_h,
            bilanciamento: [1.0; 3],
            camera_a_709: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            origine_colore: OrigineColore::Generica,
            orientamento: 6,
            esposizione_base: 0.5,
            fotocamera: "Prova".into(),
        };
        img.dati = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| rgb[usize::from(img.colore(x, y))])
            .collect();
        img
    }

    const XTRANS: [u8; 36] = [
        1, 1, 0, 1, 1, 2, //
        1, 1, 2, 1, 1, 0, //
        2, 0, 1, 0, 2, 1, //
        1, 1, 2, 1, 1, 0, //
        1, 1, 0, 1, 1, 2, //
        0, 2, 1, 2, 0, 1,
    ];

    #[test]
    fn blocks_hold_every_colour() {
        assert_eq!(
            mosaico(4, 4, vec![0, 1, 1, 2], 2, [0.0; 3]).blocco_minimo(),
            2
        );
        assert_eq!(
            mosaico(6, 6, XTRANS.to_vec(), 6, [0.0; 3]).blocco_minimo(),
            3
        );
    }

    #[test]
    fn binning_keeps_a_flat_colour_and_the_metadata() {
        let rgb = [0.6, 0.3, 0.1];
        for (cfa, cw) in [(vec![0, 1, 1, 2], 2), (XTRANS.to_vec(), 6)] {
            let img = mosaico(120, 90, cfa, cw, rgb);
            assert!(img.ridotta(200).is_none());
            let r = img.ridotta(50).expect("binned");
            assert!(
                r.width <= 50 && r.height <= 50 && r.width > 0,
                "{}x{}",
                r.width,
                r.height
            );
            assert_eq!(
                (r.canali, r.orientamento, r.fotocamera.as_str()),
                (3, 6, "Prova")
            );
            assert_eq!(r.dati.len(), (r.width * r.height * 3) as usize);
            for p in r.dati.chunks_exact(3) {
                for c in 0..3 {
                    assert!((p[c] - rgb[c]).abs() < 1e-6, "{p:?}");
                }
            }
        }
    }
}
