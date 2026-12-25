//! Photos laid out on paper, one or many to a page, and written as a PDF: prints and contact
//! sheets.

use crate::Rgba8;
use lightcraft_codecs::encode::{ChromaSubsampling, EncodeImage, EncodeMeta, encode_jpeg};
use lightcraft_engine::text::TextLayout;
use std::io::Write as _;
use std::path::PathBuf;

/// The papers, in the order shown: name and size in millimetres, upright.
pub const CARTE: [(&str, f64, f64); 6] = [
    ("A4", 210.0, 297.0),
    ("A3", 297.0, 420.0),
    ("Letter", 215.9, 279.4),
    ("10 × 15 cm", 101.6, 152.4),
    ("13 × 18 cm", 127.0, 177.8),
    ("20 × 30 cm", 203.2, 304.8),
];

const MM: f64 = 25.4;
/// Dots an inch of the pages written.
pub const PUNTI: f64 = 300.0;

/// How the photos go on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pagina {
    /// Which of [`CARTE`].
    pub carta: usize,
    /// The paper lies on its side.
    pub orizzontale: bool,
    /// Photos across.
    pub colonne: usize,
    /// Photos down.
    pub righe: usize,
    /// White around the page, millimetres.
    pub margine: f64,
    /// The photo's name under it.
    pub nomi: bool,
    /// The photo fills its place, cut where it does not fit; or it is shown whole.
    pub riempi: bool,
}

impl Pagina {
    /// Width and height in millimetres.
    #[must_use]
    pub fn misure(&self) -> (f64, f64) {
        let (_, w, h) = CARTE[self.carta.min(CARTE.len() - 1)];
        if self.orizzontale { (h, w) } else { (w, h) }
    }

    /// Photos on a page.
    #[must_use]
    pub fn per_pagina(&self) -> usize {
        self.colonne.max(1) * self.righe.max(1)
    }

    /// Pages `foto` photos take.
    #[must_use]
    pub fn pagine(&self, foto: usize) -> usize {
        foto.div_ceil(self.per_pagina())
    }

    /// The place of photo `i` of a page, without its name, in millimetres `(x, y, w, h)`.
    fn posto(&self, i: usize) -> (f64, f64, f64, f64) {
        let (w, h) = self.misure();
        let (c, r) = (self.colonne.max(1), self.righe.max(1));
        let spazio = if c * r > 1 { 4.0 } else { 0.0 };
        let cw = (w - 2.0 * self.margine - spazio * (c - 1) as f64) / c as f64;
        let ch = (h - 2.0 * self.margine - spazio * (r - 1) as f64) / r as f64;
        let nome = if self.nomi { self.corpo(ch) * 1.5 } else { 0.0 };
        (
            self.margine + (i % c) as f64 * (cw + spazio),
            self.margine + (i / c) as f64 * (ch + spazio),
            cw,
            ch - nome,
        )
    }

    /// The height of the names, for places `alto` high.
    fn corpo(&self, alto: f64) -> f64 {
        (alto * 0.06).clamp(1.8, 3.6)
    }

    /// The long side, in dots, a photo needs to fill its place at `punti` an inch.
    #[must_use]
    pub fn lato(&self, punti: f64) -> u32 {
        let (_, _, w, h) = self.posto(0);
        // Filling, the side that is cut is longer than its place.
        let di_piu = if self.riempi { 1.6 } else { 1.0 };
        (w.max(h) * di_piu / MM * punti).ceil() as u32
    }
}

/// Draws a page: the photos in their places, `None` for those that cannot be read, with names.
#[must_use]
pub fn disegna(p: &Pagina, foto: &[(Option<Rgba8>, String)], punti: f64) -> Rgba8 {
    let k = punti / MM;
    let (w, h) = p.misure();
    let (w, h) = ((w * k).round() as usize, (h * k).round() as usize);
    let mut out = Rgba8 {
        width: w,
        height: h,
        data: vec![[255; 4]; w * h],
    };
    for (i, (img, nome)) in foto.iter().take(p.per_pagina()).enumerate() {
        let (x, y, cw, ch) = p.posto(i);
        let (x, y, cw, ch) = (x * k, y * k, cw * k, ch * k);
        let mut sotto = y + ch;
        if let Some(img) = img.as_ref().filter(|i| !i.data.is_empty()) {
            let (iw, ih) = (img.width as f64, img.height as f64);
            let s = if p.riempi {
                (cw / iw).max(ch / ih)
            } else {
                (cw / iw).min(ch / ih)
            };
            let (dw, dh) = ((iw * s).min(cw), (ih * s).min(ch));
            let (dx, dy) = (x + (cw - dw) / 2.0, y + (ch - dh) / 2.0);
            // From a page dot back to the photo, around its middle.
            incolla(&mut out, img, (dx, dy, dw, dh), s);
            sotto = dy + dh;
        }
        if p.nomi {
            let (_, _, _, solo) = p.posto(0);
            let px = p.corpo(solo) * k;
            scrivi(&mut out, nome, (x, sotto + px * 0.35, cw), px as f32);
        }
    }
    out
}

fn incolla(out: &mut Rgba8, img: &Rgba8, (x, y, w, h): (f64, f64, f64, f64), s: f64) {
    let (x0, y0) = (x.round() as usize, y.round() as usize);
    let x1 = ((x + w).round() as usize).min(out.width);
    let y1 = ((y + h).round() as usize).min(out.height);
    let (mx, my) = (x + w / 2.0, y + h / 2.0);
    // Shrinking a lot, a dot is the mean of a few of the photo's.
    let n = (1.0 / s).ceil().clamp(1.0, 4.0) as usize;
    let punto = |u: f64, v: f64| {
        let u = u.clamp(0.0, (img.width - 1) as f64);
        let v = v.clamp(0.0, (img.height - 1) as f64);
        let (a, b) = (u as usize, v as usize);
        let (fu, fv) = (u - a as f64, v - b as f64);
        let (a1, b1) = ((a + 1).min(img.width - 1), (b + 1).min(img.height - 1));
        let q = |a: usize, b: usize| img.data[b * img.width + a].map(f64::from);
        let (p00, p10, p01, p11) = (q(a, b), q(a1, b), q(a, b1), q(a1, b1));
        std::array::from_fn::<f64, 3, _>(|c| {
            (p00[c] * (1.0 - fu) + p10[c] * fu) * (1.0 - fv)
                + (p01[c] * (1.0 - fu) + p11[c] * fu) * fv
        })
    };
    for r in y0..y1 {
        for c in x0..x1 {
            let mut somma = [0.0; 3];
            for j in 0..n {
                for i in 0..n {
                    let di = |k: usize| (k as f64 + 0.5) / n as f64;
                    let u = (c as f64 + di(i) - mx) / s + img.width as f64 / 2.0 - 0.5;
                    let v = (r as f64 + di(j) - my) / s + img.height as f64 / 2.0 - 0.5;
                    for (t, p) in somma.iter_mut().zip(punto(u, v)) {
                        *t += p;
                    }
                }
            }
            let k = (n * n) as f64;
            let [a, b, d] = somma.map(|v| (v / k).round() as u8);
            out.data[r * out.width + c] = [a, b, d, 255];
        }
    }
}

/// Writes `testo` in the middle of a line `largo` wide, shortened to fit.
fn scrivi(out: &mut Rgba8, testo: &str, (x, y, largo): (f64, f64, f64), px: f32) {
    let mut t = testo.to_owned();
    let riga = loop {
        let Some(l) = TextLayout::new(&t, px, false, &[]) else {
            return;
        };
        if f64::from(l.width) <= largo || t.chars().count() < 4 {
            break l;
        }
        // The end tells photos apart: the middle goes.
        let v: Vec<char> = t.chars().filter(|c| *c != '…').collect();
        let m = v.len() / 2;
        t = v[..m - 1]
            .iter()
            .chain(std::iter::once(&'…'))
            .chain(&v[m + 1..])
            .collect();
    };
    let da = x + (largo - f64::from(riga.width)) / 2.0;
    let (w, h) = (out.width as i32, out.height as i32);
    riga.draw(da as f32, y as f32, |x, y, k| {
        if (0..w).contains(&x) && (0..h).contains(&y) {
            let p = &mut out.data[(y * w + x) as usize];
            for v in &mut p[..3] {
                *v = (f32::from(*v) * (1.0 - k) + 60.0 * k) as u8;
            }
        }
    });
}

/// Writes the photos of `foto` as a PDF. `apri` develops one so that its long side is as given;
/// `avanti` hears how many are on paper and stops everything by answering `false` (`Ok(None)`).
///
/// # Errors
/// A page cannot be written.
pub fn pdf(
    p: &Pagina,
    foto: &[PathBuf],
    apri: &dyn Fn(&PathBuf, u32) -> Option<Rgba8>,
    avanti: &dyn Fn(usize) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let (w, h) = p.misure();
    let (w, h) = (w / MM * 72.0, h / MM * 72.0);
    let lato = p.lato(PUNTI);
    let mut fatte = 0;
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    // Where each object starts: 1 the catalogue, 2 the pages, then three a page.
    let quante = p.pagine(foto.len());
    let mut dove = vec![0; 3 + quante * 3];
    for (n, di_pagina) in foto.chunks(p.per_pagina()).enumerate() {
        let mut celle = Vec::with_capacity(di_pagina.len());
        for f in di_pagina {
            let nome = f
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            celle.push((apri(f, lato), nome));
            fatte += 1;
            if !avanti(fatte) {
                return Ok(None);
            }
        }
        let img = disegna(p, &celle, PUNTI);
        let jpg = encode_jpeg(
            &EncodeImage::rgba8(&img),
            94,
            ChromaSubsampling::S444,
            &EncodeMeta::default(),
        )
        .map_err(|e| e.to_string())?;
        let id = 3 + n * 3;
        dove[id] = out.len();
        let _ = write!(
            out,
            "{id} 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 {w:.2} {h:.2}]/Contents {} 0 R/Resources<</XObject<</F {} 0 R>>>>>>\nendobj\n",
            id + 1,
            id + 2
        );
        let disegno = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /F Do Q");
        dove[id + 1] = out.len();
        let _ = write!(
            out,
            "{} 0 obj\n<</Length {}>>\nstream\n{disegno}\nendstream\nendobj\n",
            id + 1,
            disegno.len()
        );
        dove[id + 2] = out.len();
        let _ = write!(
            out,
            "{} 0 obj\n<</Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Length {}>>\nstream\n",
            id + 2,
            img.width,
            img.height,
            jpg.len()
        );
        out.extend_from_slice(&jpg);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    }
    dove[1] = out.len();
    out.extend_from_slice(b"1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n");
    dove[2] = out.len();
    let figli: String = (0..quante).map(|n| format!("{} 0 R ", 3 + n * 3)).collect();
    let _ = write!(
        out,
        "2 0 obj\n<</Type/Pages/Count {quante}/Kids[{figli}]>>\nendobj\n"
    );
    let indice = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", dove.len());
    for d in &dove[1..] {
        let _ = writeln!(out, "{d:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{indice}\n%%EOF\n",
        dove.len()
    );
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tinta(w: usize, h: usize, c: [u8; 4]) -> Rgba8 {
        Rgba8 {
            width: w,
            height: h,
            data: vec![c; w * h],
        }
    }

    const P: Pagina = Pagina {
        carta: 0,
        orizzontale: false,
        colonne: 2,
        righe: 3,
        margine: 10.0,
        nomi: true,
        riempi: false,
    };

    #[test]
    fn photos_stay_in_their_place_whole_or_filling_it() {
        let rossa = || Some(tinta(300, 100, [200, 0, 0, 255]));
        let foto: Vec<_> = (0..4).map(|i| (rossa(), format!("IMG_{i}"))).collect();
        let conta = |img: &Rgba8| img.data.iter().filter(|p| p[1] < 5 && p[0] > 190).count();
        let intera = disegna(&P, &foto, 72.0);
        assert_eq!((intera.width, intera.height), (595, 842));
        let (_, _, cw, ch) = P.posto(0);
        let k = 72.0 / MM;
        let attesi = 4.0 * (cw * k) * (cw * k / 3.0);
        assert!((conta(&intera) as f64 / attesi - 1.0).abs() < 0.03);
        assert!(intera.data[..595 * 20].iter().all(|p| *p == [255; 4]));
        // Names are written.
        assert!(intera.data.iter().any(|p| p[0] < 100));
        let piena = disegna(&Pagina { riempi: true, ..P }, &foto, 72.0);
        let attesi = 4.0 * cw * k * ch * k;
        assert!((conta(&piena) as f64 / attesi - 1.0).abs() < 0.03);
    }

    #[test]
    fn the_pdf_has_its_pages_and_a_right_index() {
        let foto: Vec<PathBuf> = (0..8).map(|i| format!("/x/{i}.jpg").into()).collect();
        let apri = |_: &PathBuf, lato: u32| Some(tinta(lato as usize, 60, [0, 90, 0, 255]));
        let b = pdf(&P, &foto, &apri, &|_| true)
            .expect("pdf")
            .expect("whole");
        if let Some(d) = std::env::var_os("KROMA_VEDI") {
            std::fs::write(std::path::Path::new(&d).join("stampa.pdf"), &b).expect("file");
        }
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("/Count 2"));
        let da = |s: &[u8]| b.windows(s.len()).rposition(|w| w == s).expect("there");
        let x = da(b"xref\n0 ");
        // `startxref` holds "xref" too: the table is before it.
        let tabella = String::from_utf8_lossy(&b[x..]).into_owned();
        for (i, r) in tabella.lines().skip(3).take(8).enumerate() {
            let a: usize = r[..10].parse().expect("offset");
            let voluto = format!("{} 0 obj", i + 1);
            assert_eq!(&b[a..a + voluto.len()], voluto.as_bytes());
        }
        assert!(pdf(&P, &foto, &apri, &|n| n < 3).expect("pdf").is_none());
    }
}
