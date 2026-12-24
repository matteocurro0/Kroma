//! Opens and develops every photo in `KROMA_RAW_SAMPLES` (skipped when unset); previews go to
//! `KROMA_SAVE_DIR` when set.

use kroma_motore::{Risultato, StageCache, carica, sviluppa};

#[test]
fn every_sample_opens_and_develops() {
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        eprintln!("KROMA_RAW_SAMPLES not set, skipping");
        return;
    };
    let mut file: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    file.sort();
    let mut aperti = 0;
    for path in file {
        let t = std::time::Instant::now();
        let foto = match carica(&path, 2000) {
            Ok(f) => f,
            Err(kroma_motore::ErroreCarica::NonImmagine) => continue,
            Err(e) => panic!("{}: {e}", path.display()),
        };
        let caricata = t.elapsed();
        let piena = kroma_motore::dimensioni_piene(&foto, &foto.impostazioni_iniziali());
        eprintln!(
            "  full size {piena:?} from a {}x{} source ({:?})",
            foto.sorgente.width, foto.sorgente.height, foto.info.native_size
        );
        let s = foto.impostazioni_iniziali();
        let cache = StageCache::default();
        let t = std::time::Instant::now();
        let r = sviluppa(&foto, &s, 1200, 1200, &cache);
        let (w, h) = r.dimensioni();
        let Risultato::Pixel {
            immagine,
            istogramma,
        } = r
        else {
            panic!("no window device in tests")
        };
        let n = (w * h) as f64;
        let media = immagine.data.iter().map(|p| f64::from(p[1])).sum::<f64>() / n;
        eprintln!(
            "{}: {} {}x{} raw={} as-shot {:.0} K, open {:.0} ms, develop {:.0} ms, mean green {media:.0}, histogram total {}",
            foto.nome,
            foto.fotocamera(),
            w,
            h,
            foto.info.raw,
            foto.info.as_shot_temp,
            caricata.as_secs_f64() * 1e3,
            t.elapsed().as_secs_f64() * 1e3,
            istogramma.total
        );
        assert!(
            (10.0..245.0).contains(&media),
            "{}: mean green {media}",
            foto.nome
        );
        if let Some(out) = std::env::var_os("KROMA_SAVE_DIR") {
            let f = std::fs::File::create(
                std::path::Path::new(&out).join(format!("{}.png", foto.nome)),
            )
            .expect("png");
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let px: Vec<u8> = immagine.data.iter().flatten().copied().collect();
            enc.write_header()
                .expect("header")
                .write_image_data(&px)
                .expect("png");
        }
        aperti += 1;
    }
    assert!(aperti > 0, "no photo in the folder");
}

/// Every raw sample has a quick thumbnail (its embedded JPEG), and a developed one.
#[test]
fn every_sample_has_thumbnails() {
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        return;
    };
    for e in std::fs::read_dir(&dir).expect("dir").filter_map(Result::ok) {
        let bytes = std::fs::read(e.path()).expect("read");
        if !kroma_motore::e_foto(&bytes) {
            continue;
        }
        let t = std::time::Instant::now();
        let r = kroma_motore::miniature::rapida(&bytes, 320).expect("embedded preview");
        let tr = t.elapsed();
        assert!(
            r.width.max(r.height) <= 320 && r.width > 100,
            "{}x{}",
            r.width,
            r.height
        );
        let t = std::time::Instant::now();
        let s = kroma_motore::miniature::sviluppata(
            bytes,
            &kroma_motore::DevelopSettings::default(),
            320,
        )
        .expect("developed");
        eprintln!(
            "{:?}: quick {}x{} in {tr:?}, developed {}x{} in {:?}",
            e.file_name(),
            r.width,
            r.height,
            s.width,
            s.height,
            t.elapsed()
        );
        assert!(s.width.max(s.height) <= 320 && s.width > 100);
    }
}

/// Auto straighten levels a sharp horizon tilted by 4°.
#[test]
fn auto_straighten_levels_a_tilted_horizon() {
    let (w, h) = (1200usize, 800usize);
    let t = 4f64.to_radians().tan();
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            // Sky above a line that drops to the right by 4°, with a few long straight fences.
            let bordo = h as f64 / 2.0 + (x as f64 - w as f64 / 2.0) * t;
            let fence = ((y as f64 - (x as f64 - w as f64 / 2.0) * t) as i64).rem_euclid(80) < 2;
            let v = if (y as f64) < bordo {
                0.8
            } else if fence {
                0.6
            } else {
                0.08
            };
            data.push([v as f32; 3]);
        }
    }
    let foto = kroma_motore::Foto {
        percorso: "orizzonte.png".into(),
        nome: "orizzonte.png".into(),
        sorgente: std::sync::Arc::new(kroma_motore::Rgb32f {
            width: w,
            height: h,
            data,
        }),
        info: kroma_motore::SourceInfo::default(),
        meta: Default::default(),
    };
    let mut s = foto.impostazioni_iniziali();
    let a = kroma_motore::ritaglio::raddrizza_auto(&mut s, &foto).expect("a horizon");
    eprintln!("auto straighten: {a}°");
    assert!((a.abs() - 4.0).abs() < 0.5, "{a}");
}

/// The 200D exported as JPEG (2048 px, sRGB), PNG and 16-bit TIFF (full size, Adobe RGB): each
/// file decodes, at the size asked, with its colour profile.
#[test]
fn exports_jpeg_png_tiff() {
    use kroma_motore::esporta::{Formato, Opzioni, Spazio, esporta, nome_libero};
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        return;
    };
    let src = std::path::Path::new(&dir).join("IMG_1813.CR2");
    let foto = kroma_motore::carica(&src, usize::MAX).expect("open");
    let mut s = foto.impostazioni_iniziali();
    s.light.exposure = 0.3;
    let out = std::env::temp_dir().join(format!("kroma-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    for (o, atteso) in [
        (
            Opzioni {
                formato: Formato::Jpeg(90),
                spazio: Spazio::Srgb,
                lato: Some(2048),
                metadati: true,
            },
            2048,
        ),
        (
            Opzioni {
                formato: Formato::Png,
                spazio: Spazio::DisplayP3,
                lato: Some(1000),
                metadati: false,
            },
            1000,
        ),
        (
            Opzioni {
                formato: Formato::Tiff16,
                spazio: Spazio::AdobeRgb,
                lato: None,
                metadati: true,
            },
            6000,
        ),
    ] {
        let p = nome_libero(&out, &src, o.estensione());
        let t = std::time::Instant::now();
        let (w, h) = esporta(&foto, &s, &o, &p).expect("export");
        let bytes = std::fs::read(&p).expect("written");
        let d = lightcraft_codecs_check(&bytes);
        eprintln!(
            "{}: {w}x{h}, {} KB in {:?}, decoded {d:?}",
            p.display(),
            bytes.len() / 1024,
            t.elapsed()
        );
        assert_eq!(w.max(h), atteso);
        assert_eq!(d.0.max(d.1), atteso as usize);
    }
    // A second export never overwrites the first.
    let p2 = nome_libero(&out, &src, "jpg");
    assert!(
        p2.file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("-2.jpg"),
        "{}",
        p2.display()
    );
    let _ = std::fs::remove_dir_all(&out);
}

/// Width and height of an image file, read back through Kroma's own loader.
fn lightcraft_codecs_check(bytes: &[u8]) -> (usize, usize) {
    let f =
        kroma_motore::carica_byte(std::path::Path::new("x"), bytes, usize::MAX).expect("decodes");
    (f.sorgente.width, f.sorgente.height)
}

/// With HDR on, a photo develops to float pixels, some above SDR white (the HDR window's input).
#[test]
fn hdr_develops_to_float_above_white() {
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        eprintln!("KROMA_RAW_SAMPLES not set, skipping");
        return;
    };
    let path = std::path::Path::new(&dir).join("IMG_1813.CR2");
    if !path.exists() {
        eprintln!("IMG_1813.CR2 missing, skipping");
        return;
    }
    let foto = carica(&path, 1200).expect("open");
    let mut s = foto.impostazioni_iniziali();
    kroma_motore::imposta_opzione(&mut s, "hdr.enabled", true);
    // Brighter, so the snow goes past white.
    kroma_motore::imposta(&mut s, &foto, "light.exposure", 1.5);
    let cache = StageCache::default();
    let (_, hdr) = kroma_motore::sviluppa_hdr(&foto, &s, 800, 800, None, None, &cache);
    let Some(kroma_motore::FotoHdr::Float { w, h, rgb: px }) = hdr else {
        panic!("no float render in memory");
    };
    assert_eq!(px.len(), (w * h * 3) as usize);
    let max = px.iter().copied().fold(0.0f32, f32::max);
    eprintln!("  HDR {w}x{h}, brightest {max:.2}x SDR white");
    assert!(max > 1.05, "nothing above SDR white: {max}");
}
