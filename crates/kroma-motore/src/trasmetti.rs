//! Developed pictures on their way to another device: a JPEG, and for HDR ones a second JPEG
//! that says how much brighter than it each pixel is (the way Ultra HDR photos do).

use crate::{HdrInMemoria, Rgba8};
use lightcraft_codecs::{ChromaSubsampling, EncodeImage, EncodeMeta, encode_jpeg};
use lightcraft_color::transfer::srgb_to_linear;

/// Added to both sides of the ratio, so that black divides by something.
const PIEDE: f32 = 1.0 / 64.0;

fn jpeg(i: &Rgba8, qualita: u8, fine: bool) -> Result<Vec<u8>, String> {
    let c = if fine {
        ChromaSubsampling::S444
    } else {
        ChromaSubsampling::S420
    };
    encode_jpeg(&EncodeImage::rgba8(i), qualita, c, &EncodeMeta::default())
        .map_err(|e| e.to_string())
}

/// Packs `i` (`svelta`: smaller, for a picture shown for an instant) with its HDR picture. The
/// bytes, how many are the first JPEG, and the stops of the second.
pub fn scrivi(
    i: &Rgba8,
    hdr: Option<&HdrInMemoria>,
    svelta: bool,
) -> Result<(Vec<u8>, u32, Option<f32>), String> {
    let q = if svelta { 82 } else { 94 };
    let mut fuori = jpeg(i, q, !svelta)?;
    let base = u32::try_from(fuori.len()).map_err(|e| e.to_string())?;
    let Some((w, h, rgb)) = hdr else {
        return Ok((fuori, base, None));
    };
    if (*w as usize, *h as usize) != (i.width, i.height) || rgb.len() != i.data.len() * 3 {
        return Err("the two pictures differ in size".into());
    }
    let massimo = rgb.iter().copied().fold(1.0f32, f32::max);
    let stop = massimo.log2().clamp(0.1, 10.0);
    let lineare: Vec<f32> = (0..256)
        .map(|v| srgb_to_linear(v as f32 / 255.0) + PIEDE)
        .collect();
    let data = i
        .data
        .iter()
        .zip(rgb.as_chunks::<3>().0)
        .map(|(p, h)| {
            let g = |k: usize| {
                let s = ((h[k].max(0.0) + PIEDE) / lineare[usize::from(p[k])]).log2();
                (s / stop * 255.0).round().clamp(0.0, 255.0) as u8
            };
            [g(0), g(1), g(2), 255]
        })
        .collect();
    let aumento = Rgba8 {
        width: i.width,
        height: i.height,
        data,
    };
    fuori.extend(jpeg(&aumento, q, !svelta)?);
    Ok((fuori, base, Some(stop)))
}

/// A JPEG alone, for thumbnails.
pub fn piccola(i: &Rgba8) -> Result<Vec<u8>, String> {
    jpeg(i, 85, false)
}

/// Reads a JPEG [`piccola`] or [`scrivi`] made.
pub fn leggi_jpeg(b: &[u8]) -> Result<Rgba8, String> {
    // Larger than any screen is not a picture for one.
    let (h, lato) = (
        lightcraft_codecs::read_header(b).map_err(|e| e.to_string())?,
        16384,
    );
    if h.width > lato || h.height > lato {
        return Err("too large".into());
    }
    lightcraft_codecs::decode_jpeg_srgb8_fit(b, lato, lato)
        .map_err(|e| e.to_string())?
        .map(|(i, _)| i)
        .ok_or_else(|| "not a plain JPEG".into())
}

/// Unpacks what [`scrivi`] made.
pub fn leggi(
    b: &[u8],
    base: u32,
    stop: Option<f32>,
) -> Result<(Rgba8, Option<HdrInMemoria>), String> {
    let (prima, seconda) = b
        .split_at_checked(base as usize)
        .ok_or("the picture is cut")?;
    let i = leggi_jpeg(prima)?;
    let Some(stop) = stop.filter(|s| s.is_finite()) else {
        return Ok((i, None));
    };
    let a = leggi_jpeg(seconda)?;
    if (a.width, a.height) != (i.width, i.height) {
        return Err("the two pictures differ in size".into());
    }
    let volte: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0 * stop).exp2()).collect();
    let lineare: Vec<f32> = (0..256)
        .map(|v| srgb_to_linear(v as f32 / 255.0) + PIEDE)
        .collect();
    let rgb = i
        .data
        .iter()
        .zip(&a.data)
        .flat_map(|(p, a)| {
            std::array::from_fn::<f32, 3, _>(|k| {
                (lineare[usize::from(p[k])] * volte[usize::from(a[k])] - PIEDE).max(0.0)
            })
        })
        .collect();
    let misura = (i.width as u32, i.height as u32);
    Ok((i, Some((misura.0, misura.1, rgb))))
}

/// The histogram of a picture that came from another device.
#[must_use]
pub fn istogramma(i: &Rgba8, hdr: Option<&HdrInMemoria>) -> crate::Histogram {
    match hdr {
        Some((_, _, rgb)) => {
            let massimo = rgb.iter().copied().fold(1.0f32, f32::max);
            crate::Histogram::of_hdr(rgb.as_chunks::<3>().0, massimo.log2().max(1.0))
        }
        None => crate::Histogram::of_srgb8(i),
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    /// `v`, linear, as an 8-bit code.
    fn codice(v: f32) -> u8 {
        (lightcraft_color::transfer::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8
    }

    #[test]
    fn an_hdr_picture_arrives_as_bright_as_it_left() {
        let (w, h) = (96usize, 64usize);
        let rgb: Vec<f32> = (0..w * h)
            .flat_map(|i| {
                let v = (i % w) as f32 / w as f32 * 6.0;
                [v, v * 0.8, v * 0.6]
            })
            .collect();
        let img = Rgba8 {
            width: w,
            height: h,
            data: rgb
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| [codice(p[0]), codice(p[1]), codice(p[2]), 255])
                .collect(),
        };
        let hdr = (w as u32, h as u32, rgb);
        let (b, base, stop) = scrivi(&img, Some(&hdr), false).expect("packs");
        let (i, d) = leggi(&b, base, stop).expect("reads");
        assert_eq!((i.width, i.height), (w, h));
        let d = d.expect("hdr").2;
        for (a, b) in hdr.2.iter().zip(&d) {
            assert!((a - b).abs() < 0.03 + a * 0.08, "{a} {b}");
        }
        assert!(leggi(&b[..b.len() / 3], base, stop).is_err());
        let (b, base, stop) = scrivi(&img, None, true).expect("packs");
        assert!(leggi(&b, base, stop).expect("reads").1.is_none());
    }
}
