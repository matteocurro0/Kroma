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
        profilo: String::new(),
        pulita: None,
    };
    let mut s = foto.impostazioni_iniziali();
    let a = kroma_motore::ritaglio::raddrizza_auto(&mut s, &foto).expect("a horizon");
    eprintln!("auto straighten: {a}°");
    assert!((a.abs() - 4.0).abs() < 0.5, "{a}");
}

/// The 200D exported in every format: each file decodes, at the size asked. Those developed in
/// HDR say so, and the JPEG carries a map that brightens the lights.
#[test]
fn exports_every_format() {
    use kroma_motore::esporta::{
        Filigrana, Formato, Nitidezza, Opzioni, Spazio, esporta, nome_da, nome_libero,
    };
    let Some(dir) = std::env::var_os("KROMA_RAW_SAMPLES") else {
        return;
    };
    let src = std::path::Path::new(&dir).join("IMG_1813.CR2");
    let foto = kroma_motore::carica(&src, usize::MAX).expect("open");
    let mut s = foto.impostazioni_iniziali();
    s.light.exposure = 0.8;
    let mut hdr = s.clone();
    hdr.hdr.enabled = true;
    let mut segni = kroma_motore::sidecar::Sidecar::nuovo(s.clone());
    segni.titolo = "Prova".into();
    segni.parole = vec!["lago".into()];
    let out = std::env::temp_dir().join(format!("kroma-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let base = Opzioni {
        lato: Some(1000),
        autore: "Ada".into(),
        ..Opzioni::default()
    };
    let di = |formato| Opzioni {
        formato,
        ..base.clone()
    };
    for (nome, o, s, atteso) in [
        (
            "jpeg",
            Opzioni {
                lato: Some(2048),
                nitidezza: Nitidezza::Schermo,
                filigrana: Some(Filigrana {
                    testo: "© Ada".into(),
                    posto: 0,
                    opacita: 0.8,
                    misura: 0.05,
                }),
                ..di(Formato::Jpeg(90))
            },
            &s,
            2048,
        ),
        (
            "leggero",
            Opzioni {
                limite_kb: Some(120),
                ..di(Formato::Jpeg(95))
            },
            &s,
            1000,
        ),
        ("jpeghdr", di(Formato::Jpeg(90)), &hdr, 1000),
        (
            "png",
            Opzioni {
                spazio: Spazio::DisplayP3,
                metadati: false,
                ..di(Formato::Png)
            },
            &s,
            1000,
        ),
        ("pnghdr", di(Formato::Png), &hdr, 1000),
        (
            "tiff",
            Opzioni {
                spazio: Spazio::AdobeRgb,
                lato: None,
                ..di(Formato::Tiff16)
            },
            &s,
            6000,
        ),
        ("avif", di(Formato::Avif(80)), &s, 1000),
        ("avifhdr", di(Formato::Avif(80)), &hdr, 1000),
        ("jxl", di(Formato::Jxl(85)), &s, 1000),
        ("jxlhdr", di(Formato::Jxl(85)), &hdr, 1000),
        ("webp", di(Formato::Webp), &s, 1000),
        ("psd", di(Formato::Psd), &s, 1000),
        ("dng", di(Formato::Dng), &s, 6000),
    ] {
        let p = nome_libero(&out, nome, o.estensione());
        let t = std::time::Instant::now();
        let (w, h) = esporta(&foto, s, Some(&segni), &o, &p).expect(nome);
        let bytes = std::fs::read(&p).expect("written");
        eprintln!(
            "{nome}: {w}x{h}, {} KB in {:?}",
            bytes.len() / 1024,
            t.elapsed()
        );
        if nome == "dng" {
            // The sensor's own size, masked borders included.
            assert!(w.max(h) >= atteso, "{w}x{h}");
        } else {
            assert_eq!(w.max(h), atteso, "{nome}");
        }
        let d = kroma_motore::carica_byte(&p, &bytes, usize::MAX).expect(nome);
        assert!(
            d.sorgente.width.max(d.sorgente.height) + 200 >= atteso as usize,
            "{nome}"
        );
        if nome == "leggero" {
            assert!(bytes.len() <= 120 * 1024);
        }
        if nome == "jpeghdr" {
            let g = lightcraft_codecs::gainmap::read_jpeg(&bytes).expect("a gain map");
            assert!(g.gain.data.iter().any(|v| *v > 0));
        }
        if nome == "jpeg" {
            assert_eq!(d.meta.title.as_deref(), Some("Prova"));
            assert_eq!(d.meta.keywords, ["lago"]);
            assert!(d.meta.artist.is_some());
            assert!(lightcraft_codecs::gainmap::read_jpeg(&bytes).is_none());
        }
    }
    // A second export never overwrites the first.
    assert!(nome_libero(&out, "jpeg", "jpg").ends_with("jpeg-2.jpg"));
    let n = nome_da("{date}_{seq}", &src, &foto.meta, 2);
    assert!(n.len() == 12 && n.ends_with("_002"), "{n}");
    let _ = std::fs::remove_dir_all(&out);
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
    let (_, hdr) =
        kroma_motore::sviluppa_hdr(&foto, &s, 800, 800, None, Default::default(), &cache);
    let Some(kroma_motore::FotoHdr::Float { w, h, rgb: px }) = hdr else {
        panic!("no float render in memory");
    };
    assert_eq!(px.len(), (w * h * 3) as usize);
    let max = px.iter().copied().fold(0.0f32, f32::max);
    eprintln!("  HDR {w}x{h}, brightest {max:.2}x SDR white");
    assert!(max > 1.05, "nothing above SDR white: {max}");
}
