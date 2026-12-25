//! Which way positive distortion bends the picture: the lens group's grid draws it.

use kroma_motore::{DevelopSettings, Foto, Rgb32f, Risultato, SourceInfo, StageCache, controls};

#[test]
fn positive_distortion_pushes_the_corners_outwards() {
    // A white vertical line at a fifth of the width on black.
    let mut img = Rgb32f::filled(400, 400, [0.0; 3]);
    for y in 0..400 {
        for x in 78..82 {
            img.data[y * 400 + x] = [0.8; 3];
        }
    }
    let foto = Foto {
        percorso: "riga.png".into(),
        nome: "riga.png".into(),
        sorgente: std::sync::Arc::new(img),
        info: SourceInfo::default(),
        meta: Default::default(),
        profilo: String::new(),
        pulita: None,
    };
    let mut s = DevelopSettings::default();
    assert!(controls::set(&mut s, "optics.distortion", 60.0));
    let Risultato::Pixel { immagine, .. } =
        kroma_motore::sviluppa(&foto, &s, 400, 400, &StageCache::default())
    else {
        panic!("no window device here")
    };
    let riga = |y: usize| {
        (0..200)
            .max_by_key(|x| immagine.data[y * immagine.width + x][1])
            .unwrap()
    };
    let (alto, mezzo) = (riga(40), riga(200));
    assert!(alto + 2 < mezzo, "top {alto}, middle {mezzo}");
}
