//! The people in the photos: faces found and told apart on the device, gathered in groups the
//! user gives a name to. Nothing leaves it. The two models are downloaded when the user asks:
//! `YuNet` (MIT) finds faces, `SFace` (Apache 2.0 as `OpenCV` labels it, trained on data it does
//! not document) tells them apart, which is why they are not inside the app.

use crate::Rgba8;
use lightcraft_faces::align::{FaceCrop, Rgb, align_to_template, crop_box};
use lightcraft_faces::known;
use lightcraft_faces::runtime::Embedder;
use lightcraft_faces::yunet::{Detector, Options};
use lightcraft_fetch::{FileSpec, download};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The long side photos are looked at: small faces in a group are still faces.
const LATO: u32 = 1600;
/// The same person, as the cosine of the two faces' vectors: the model's own advice.
const STESSO: f32 = 0.55;
/// Faces of a group compared with a new one, at most.
const CONFRONTI: usize = 40;
/// Goes up when faces must be looked for again.
const VERSIONE: u32 = 1;

/// The commit of `opencv_zoo` the models are taken from; what arrives is checked by its hash.
const DOVE: [&str; 2] = [
    "https://media.githubusercontent.com/media/opencv/opencv_zoo/25f423d0e04c31a17254620e58febd7386da523b/models",
    "https://github.com/opencv/opencv_zoo/raw/25f423d0e04c31a17254620e58febd7386da523b/models",
];
const FILE: [(&str, &str); 2] = [
    ("face_detection_yunet", "face_detection_yunet_2023mar.onnx"),
    (
        "face_recognition_sface",
        "face_recognition_sface_2021dec.onnx",
    ),
];

fn cartella(config: &Path) -> PathBuf {
    config.join("volti")
}

/// Whether the models are there.
#[must_use]
pub fn pronti(config: &Path) -> bool {
    let manifesti = [known::yunet(), known::sface()];
    FILE.iter().zip(manifesti).all(|((_, f), m)| {
        std::fs::metadata(cartella(config).join(f)).is_ok_and(|d| Some(d.len()) == m.size_bytes)
    })
}

/// Downloads the models into `config`; `avanza` is told how much is done, from 0 to 1.
///
/// # Errors
/// Why it could not.
pub fn scarica(
    config: &Path,
    ferma: &AtomicBool,
    mut avanza: impl FnMut(f32),
) -> Result<(), String> {
    let d = cartella(config);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let manifesti = [known::yunet(), known::sface()];
    let tutti: u64 = manifesti.iter().filter_map(|m| m.size_bytes).sum();
    let mut prima = 0;
    for ((dir, nome), m) in FILE.iter().zip(&manifesti) {
        let grande = m.size_bytes.unwrap_or(0);
        let file = FileSpec {
            name: nome,
            size: m.size_bytes,
            sha256: m.sha256.as_deref(),
            max: grande,
        };
        let da: Vec<String> = DOVE.iter().map(|b| format!("{b}/{dir}")).collect();
        download(
            &[file],
            &da,
            &d,
            &lightcraft_fetch::Options::default(),
            ferma,
            &mut |p| avanza((prima + p.done) as f32 / tutti as f32),
        )
        .map_err(|e| e.to_string())?;
        prima += grande;
    }
    Ok(())
}

/// A face's vector, in bytes: as good for telling people apart, and small to keep.
mod vettore {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[i8], s: S) -> Result<S::Ok, S::Error> {
        let t: String = v
            .iter()
            .map(|b| format!("{:02x}", b.cast_unsigned()))
            .collect();
        s.serialize_str(&t)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<i8>, D::Error> {
        let t = String::deserialize(d)?;
        (0..t.len() / 2)
            .map(|i| {
                t.get(i * 2..i * 2 + 2)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .map(u8::cast_signed)
                    .ok_or_else(|| serde::de::Error::custom("not a face"))
            })
            .collect()
    }
}

/// A face in a photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Volto {
    /// Left, top, right, bottom, in fractions of the photo.
    pub dove: [f32; 4],
    #[serde(with = "vettore")]
    vettore: Vec<i8>,
    /// How well it was seen.
    voto: f32,
    /// Whose it is.
    persona: u32,
    /// The user said it is not theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    non: Vec<u32>,
}

/// How alike two faces are.
fn simili(a: &[i8], b: &[i8]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0i32, 0i32, 0i32);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (i32::from(*x), i32::from(*y));
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    ab as f32 / ((aa as f32) * (bb as f32)).sqrt().max(1.0)
}

/// What sees the faces.
pub struct Occhio {
    trova: Detector,
    distingui: Embedder,
}

/// The pixels of `img` without transparency.
fn piena(img: &Rgba8) -> Vec<u8> {
    img.data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// The photo as it was taken, upright, small.
fn guardata(foto: &Path) -> Option<Rgba8> {
    let bytes = crate::copie::byte(foto).ok()?;
    crate::miniature::rapida(&bytes, LATO)
        .filter(|i| i.width.max(i.height) >= 900)
        .or_else(|| {
            crate::miniature::sviluppata(bytes, &crate::DevelopSettings::default(), LATO).ok()
        })
}

impl Occhio {
    /// Opens the models downloaded in `config`.
    ///
    /// # Errors
    /// When they are not there or damaged.
    pub fn apri(config: &Path) -> Result<Self, String> {
        let d = cartella(config);
        let b = std::fs::read(d.join(FILE[0].1)).map_err(|e| e.to_string())?;
        Ok(Self {
            trova: Detector::new(&b).map_err(|e| e.to_string())?,
            distingui: Embedder::load(&d.join(FILE[1].1), &known::sface())
                .map_err(|e| e.to_string())?,
        })
    }

    /// The faces of `foto`, nobody's yet.
    #[must_use]
    pub fn volti(&self, foto: &Path) -> Vec<Volto> {
        guardata(foto).map_or_else(Vec::new, |i| self.volti_in(&i))
    }

    fn volti_in(&self, img: &Rgba8) -> Vec<Volto> {
        let (w, h) = (img.width, img.height);
        let rgb = piena(img);
        let o = Options {
            score: 0.7,
            max_faces: 60,
            ..Options::default()
        };
        let vista = Rgb {
            data: &rgb,
            width: w,
            height: h,
        };
        let (fw, fh) = (w as f32, h as f32);
        self.trova
            .detect(&rgb, w, h, &o)
            .unwrap_or_default()
            .iter()
            .filter_map(|f| {
                // Too few pixels: they all look alike.
                if ((f.x1 - f.x0) * fw).min((f.y1 - f.y0) * fh) < 28.0 {
                    return None;
                }
                let punti = f.landmarks.map(|(x, y)| (x * fw, y * fh));
                let (a, b) = self.distingui.input_size();
                let dritto = align_to_template(&vista, &punti, a, b)?;
                let v = self
                    .distingui
                    .embed_faces(&[&dritto])
                    .into_iter()
                    .next()?
                    .ok()?;
                let alto = v.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
                Some(Volto {
                    dove: [f.x0, f.y0, f.x1, f.y1].map(|v| v.clamp(0.0, 1.0)),
                    vettore: v.iter().map(|x| (x / alto * 127.0).round() as i8).collect(),
                    voto: f.score * ((f.x1 - f.x0) * fw).min(200.0),
                    persona: 0,
                    non: Vec::new(),
                })
            })
            .collect()
    }
}

/// The face at `dove` in `foto`, `lato` pixels wide and high.
#[must_use]
pub fn ritratto(foto: &Path, dove: [f32; 4], lato: usize) -> Option<Rgba8> {
    let img = guardata(foto)?;
    let rgb = piena(&img);
    let (w, h) = (img.width as f32, img.height as f32);
    let c = crop_box(
        &Rgb {
            data: &rgb,
            width: img.width,
            height: img.height,
        },
        FaceCrop {
            bounds: (dove[0] * w, dove[1] * h, dove[2] * w, dove[3] * h),
            padding: 1.45,
            output_size: (lato, lato),
        },
    )?;
    Some(Rgba8 {
        width: lato,
        height: lato,
        data: c
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], 255])
            .collect(),
    })
}

/// What is known of a photo's faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Letta {
    /// Size and date of the file.
    impronta: [u64; 2],
    volti: Vec<Volto>,
}

/// Someone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Persona {
    /// Empty until the user gives one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    nome: String,
    /// The user does not care for them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    nascosta: bool,
}

/// Someone, as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Mostrata {
    /// Which one.
    pub chi: u32,
    /// Their name, or nothing.
    pub nome: String,
    /// In how many photos.
    pub foto: usize,
    /// Their best face: the photo and where in it.
    pub volto: (PathBuf, [f32; 4]),
}

/// Everyone in the photos.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Volti {
    #[serde(default)]
    versione: u32,
    foto: BTreeMap<PathBuf, Letta>,
    persone: BTreeMap<u32, Persona>,
}

fn impronta(foto: &Path) -> [u64; 2] {
    std::fs::metadata(foto).map_or([0; 2], |m| {
        let t = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        [m.len(), t.map_or(0, |t| t.as_secs())]
    })
}

impl Volti {
    /// Those saved at `p`, or nobody.
    #[must_use]
    pub fn carica(p: &Path) -> Self {
        std::fs::read(p)
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|v| v.versione == VERSIONE)
            .unwrap_or_else(|| Self {
                versione: VERSIONE,
                ..Self::default()
            })
    }

    /// Saves them at `p`, whole or not at all.
    ///
    /// # Errors
    /// When it cannot be written.
    pub fn salva(&self, p: &Path) -> std::io::Result<()> {
        let t = p.with_extension("json.tmp");
        std::fs::write(&t, serde_json::to_vec(self)?)?;
        std::fs::rename(t, p)
    }

    /// The photos of `foto` never looked at, or changed since. Virtual copies show the same
    /// faces as their photo and are left out.
    #[must_use]
    pub fn da_guardare(&self, foto: &[PathBuf]) -> Vec<PathBuf> {
        foto.iter()
            .filter(|p| {
                !crate::copie::e_copia(p)
                    && self.foto.get(*p).is_none_or(|l| l.impronta != impronta(p))
            })
            .cloned()
            .collect()
    }

    /// Forgets the photos `ci_e` says are not there.
    pub fn restano(&mut self, ci_e: impl Fn(&Path) -> bool) {
        self.foto.retain(|p, _| ci_e(p));
        self.pulisci();
    }

    /// The nameless with no face left are gone.
    fn pulisci(&mut self) {
        let ci_sono: HashSet<u32> = self
            .foto
            .values()
            .flat_map(|l| l.volti.iter().map(|v| v.persona))
            .collect();
        self.persone
            .retain(|i, p| !p.nome.is_empty() || ci_sono.contains(i));
    }

    /// Adds the faces found in `foto`, each to who it looks like, else to someone new.
    pub fn metti(&mut self, foto: &Path, volti: Vec<Volto>) {
        self.foto.remove(foto);
        let mut messi: Vec<Volto> = Vec::with_capacity(volti.len());
        for mut v in volti {
            // Nobody is twice in a photo.
            let presi: Vec<u32> = messi.iter().map(|m| m.persona).collect();
            v.persona = self.chi(&v, &presi).unwrap_or_else(|| self.nuova());
            messi.push(v);
        }
        self.foto.insert(
            foto.to_path_buf(),
            Letta {
                impronta: impronta(foto),
                volti: messi,
            },
        );
    }

    fn nuova(&mut self) -> u32 {
        let i = self.persone.keys().next_back().map_or(1, |i| i + 1);
        self.persone.insert(i, Persona::default());
        i
    }

    /// Everyone's faces.
    fn per_persona(&self) -> BTreeMap<u32, Vec<&Volto>> {
        let mut m: BTreeMap<u32, Vec<&Volto>> = BTreeMap::new();
        for v in self.foto.values().flat_map(|l| &l.volti) {
            m.entry(v.persona).or_default().push(v);
        }
        for v in m.values_mut() {
            v.sort_by(|a, b| b.voto.total_cmp(&a.voto));
            v.truncate(CONFRONTI);
        }
        m
    }

    /// Who `v` looks like, if anyone.
    fn chi(&self, v: &Volto, presi: &[u32]) -> Option<u32> {
        self.per_persona()
            .into_iter()
            .filter(|(i, _)| !presi.contains(i) && !v.non.contains(i))
            .map(|(i, loro)| (i, somiglia(v, &loro)))
            .filter(|(_, s)| *s >= STESSO)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Puts together the groups that turned out to be one person, now that all faces are seen.
    /// Two that have a name each stay two.
    pub fn riunisci(&mut self) {
        loop {
            let gruppi: Vec<(u32, Vec<&Volto>)> = self.per_persona().into_iter().collect();
            // Two people in one photo are two people.
            let mut insieme: HashSet<(u32, u32)> = HashSet::new();
            for l in self.foto.values() {
                for a in &l.volti {
                    for b in &l.volti {
                        insieme.insert((a.persona, b.persona));
                    }
                }
            }
            let nome = |i: u32| self.persone.get(&i).is_some_and(|p| !p.nome.is_empty());
            let mut coppie: Vec<(f32, u32, u32)> = Vec::new();
            for (k, (a, va)) in gruppi.iter().enumerate() {
                for (b, vb) in &gruppi[k + 1..] {
                    if (nome(*a) && nome(*b)) || insieme.contains(&(*a, *b)) {
                        continue;
                    }
                    let non = |v: &[&Volto], i: u32| v.iter().any(|v| v.non.contains(&i));
                    if non(va, *b) || non(vb, *a) {
                        continue;
                    }
                    let n = va.len() * vb.len();
                    let s = va
                        .iter()
                        .flat_map(|x| vb.iter().map(|y| simili(&x.vettore, &y.vettore)))
                        .sum::<f32>()
                        / n as f32;
                    if s >= STESSO * 0.92 {
                        coppie.push((s, *a, *b));
                    }
                }
            }
            if coppie.is_empty() {
                break;
            }
            // The most alike first; a group just grown is looked at again in the next round.
            coppie.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut toccati = HashSet::new();
            let mosse: Vec<(u32, u32)> = coppie
                .into_iter()
                .filter(|(_, a, b)| {
                    let libere = !toccati.contains(a) && !toccati.contains(b);
                    if libere {
                        toccati.extend([*a, *b]);
                    }
                    libere
                })
                .map(|(_, a, b)| if nome(b) { (a, b) } else { (b, a) })
                .collect();
            for (da, a) in mosse {
                self.unisci(da, a);
            }
        }
    }

    /// Everyone of `da` is `a`.
    fn unisci(&mut self, da: u32, a: u32) {
        for v in self.foto.values_mut().flat_map(|l| &mut l.volti) {
            if v.persona == da {
                v.persona = a;
            }
        }
        self.persone.remove(&da);
    }

    /// Gives `chi` a name; two with the same name are one. An empty name takes it away.
    pub fn nomina(&mut self, chi: u32, nome: &str) {
        let nome = nome.trim();
        let altra = self
            .persone
            .iter()
            .find(|(i, p)| **i != chi && !nome.is_empty() && p.nome.eq_ignore_ascii_case(nome))
            .map(|(i, _)| *i);
        if let Some(a) = altra {
            self.unisci(chi, a);
        } else if let Some(p) = self.persone.get_mut(&chi) {
            nome.clone_into(&mut p.nome);
        }
    }

    /// Does not show `chi` any more, or does again.
    pub fn nascondi(&mut self, chi: u32, si: bool) {
        if let Some(p) = self.persone.get_mut(&chi) {
            p.nascosta = si;
        }
    }

    /// The faces of `chi` in `foto` are someone else's.
    pub fn non_e(&mut self, chi: u32, foto: &[PathBuf]) {
        for p in foto {
            let Some(l) = self.foto.get(p) else { continue };
            let altri: Vec<u32> = l.volti.iter().map(|v| v.persona).collect();
            for (k, v) in l.volti.clone().into_iter().enumerate() {
                if v.persona != chi {
                    continue;
                }
                let mut v = v;
                v.non.push(chi);
                let nuova = self.chi(&v, &altri).unwrap_or_else(|| self.nuova());
                v.persona = nuova;
                if let Some(q) = self.foto.get_mut(p).and_then(|l| l.volti.get_mut(k)) {
                    *q = v;
                }
            }
        }
        self.pulisci();
    }

    /// The photos `chi` is in.
    #[must_use]
    pub fn foto_di(&self, chi: u32) -> Vec<PathBuf> {
        self.foto
            .iter()
            .filter(|(_, l)| l.volti.iter().any(|v| v.persona == chi))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// The photos of those whose name holds `testo`.
    #[must_use]
    pub fn cerca(&self, testo: &str) -> Vec<PathBuf> {
        let t = crate::archivio::piano(testo.trim());
        if t.is_empty() {
            return Vec::new();
        }
        let chi: Vec<u32> = self
            .persone
            .iter()
            .filter(|(_, p)| crate::archivio::piano(&p.nome).contains(&t))
            .map(|(i, _)| *i)
            .collect();
        self.foto
            .iter()
            .filter(|(_, l)| l.volti.iter().any(|v| chi.contains(&v.persona)))
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Those to show: the named first, by name, then the others from the most seen. Whoever has
    /// no name must be in `almeno` photos. `nascoste` shows instead those put aside.
    #[must_use]
    pub fn mostra(&self, almeno: usize, nascoste: bool) -> Vec<Mostrata> {
        let mut conti: BTreeMap<u32, (usize, &PathBuf, &Volto)> = BTreeMap::new();
        for (p, l) in &self.foto {
            for v in &l.volti {
                let c = conti.entry(v.persona).or_insert((0, p, v));
                c.0 += 1;
                if v.voto > c.2.voto {
                    (c.1, c.2) = (p, v);
                }
            }
        }
        let mut v: Vec<Mostrata> = conti
            .into_iter()
            .filter_map(|(chi, (foto, p, volto))| {
                let q = self.persone.get(&chi)?;
                (q.nascosta == nascoste && (foto >= almeno || !q.nome.is_empty())).then(|| {
                    Mostrata {
                        chi,
                        nome: q.nome.clone(),
                        foto,
                        volto: (p.clone(), volto.dove),
                    }
                })
            })
            .collect();
        v.sort_by(|a, b| {
            (a.nome.is_empty(), a.nome.to_lowercase())
                .cmp(&(b.nome.is_empty(), b.nome.to_lowercase()))
                .then(b.foto.cmp(&a.foto))
        });
        v
    }
}

/// How much `v` looks like the one these faces are of: their three nearest say it.
fn somiglia(v: &Volto, loro: &[&Volto]) -> f32 {
    let mut s: Vec<f32> = loro
        .iter()
        .map(|l| simili(&v.vettore, &l.vettore))
        .collect();
    s.sort_by(|a, b| b.total_cmp(a));
    s.truncate(3);
    s.iter().sum::<f32>() / (s.len() as f32).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face of person `chi`, a bit different each time.
    fn volto(chi: usize, quale: usize) -> Volto {
        let mut v = vec![0i8; 128];
        for (i, x) in v.iter_mut().enumerate() {
            let base = if i % 4 == chi { 90 } else { 5 };
            *x = (base + (i * 7 + quale * 13) as i32 % 23 - 11) as i8;
        }
        Volto {
            dove: [0.1, 0.1, 0.3, 0.3],
            vettore: v,
            voto: quale as f32,
            persona: 0,
            non: Vec::new(),
        }
    }

    #[test]
    fn faces_gather_by_person_and_take_names() {
        let f = |i: usize| PathBuf::from(format!("/a/{i}.jpg"));
        let mut v = Volti::carica(Path::new("/nowhere"));
        for i in 0..6 {
            // Anna in all, Bruno in half, someone once.
            let mut qui = vec![volto(0, i)];
            if i % 2 == 0 {
                qui.push(volto(1, i));
            }
            if i == 5 {
                qui.push(volto(2, i));
            }
            v.metti(&f(i), qui);
        }
        v.riunisci();
        let m = v.mostra(2, false);
        assert_eq!(m.iter().map(|m| m.foto).collect::<Vec<_>>(), [6, 3]);
        assert_eq!(v.mostra(1, false).len(), 3);
        assert_eq!(m[0].volto.0, f(5), "the best seen");
        v.nomina(m[1].chi, " Bruno ");
        assert_eq!(v.mostra(2, false)[0].nome, "Bruno");
        assert_eq!(v.cerca("brù"), [f(0), f(2), f(4)]);
        // Someone new to it who looks like Bruno is Bruno.
        v.metti(&f(9), vec![volto(1, 9)]);
        assert_eq!(v.cerca("bruno").len(), 4);
        // That one is not him: it stays apart, even when all is gathered again.
        v.non_e(m[1].chi, &[f(9)]);
        v.riunisci();
        assert_eq!(v.cerca("bruno").len(), 3);
        // The same name on two groups makes them one.
        v.nomina(m[0].chi, "bruno");
        assert_eq!(v.cerca("bruno").len(), 6);
        let p = std::env::temp_dir().join(format!("kroma-volti-{}.json", std::process::id()));
        v.salva(&p).unwrap();
        assert_eq!(Volti::carica(&p), v);
        std::fs::remove_file(&p).unwrap();
        v.restano(|p| p == f(1));
        assert_eq!(v.mostra(1, false).len(), 1);
    }

    /// With the models in `KROMA_VOLTI`: the same face, cropped and darkened, is one person;
    /// other people are not.
    #[test]
    fn real_faces() {
        let Ok(c) = std::env::var("KROMA_VOLTI") else {
            eprintln!("skipped: KROMA_VOLTI is not set");
            return;
        };
        let c = Path::new(&c);
        assert!(pronti(c));
        let o = Occhio::apri(c).unwrap();
        let mut v = Volti::default();
        let mut foto: Vec<PathBuf> = std::fs::read_dir(c.join("foto"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        foto.sort();
        for p in &foto {
            let t = std::time::Instant::now();
            let q = o.volti(p);
            eprintln!("{}: {} in {:?}", p.display(), q.len(), t.elapsed());
            v.metti(p, q);
        }
        v.riunisci();
        for m in v.mostra(1, false) {
            eprintln!("{}: {:?}", m.chi, v.foto_di(m.chi));
        }
    }
}
