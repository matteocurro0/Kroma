//! Writes a network of the graphics card ([`lightcraft_gpu::rete`]) as an ONNX file, so that it
//! can run on accelerators too. Only what those networks are made of, by hand: ONNX files are
//! protocol buffers, a few numbered fields one inside the other.

use half::f16;
use lightcraft_gpu::rete::{Misura, Rete};

/// A message being written.
#[derive(Default)]
struct Messaggio(Vec<u8>);

impl Messaggio {
    fn varint(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }

    fn intero(mut self, campo: u64, n: u64) -> Self {
        self.varint(campo << 3);
        self.varint(n);
        self
    }

    fn bytes(mut self, campo: u64, b: &[u8]) -> Self {
        self.varint(campo << 3 | 2);
        self.varint(b.len() as u64);
        self.0.extend_from_slice(b);
        self
    }

    fn testo(self, campo: u64, t: &str) -> Self {
        self.bytes(campo, t.as_bytes())
    }

    fn dentro(self, campo: u64, m: &Self) -> Self {
        self.bytes(campo, &m.0)
    }
}

fn interi(nome: &str, v: &[u64]) -> Messaggio {
    let m = Messaggio::default().testo(1, nome).intero(20, 7);
    v.iter().fold(m, |m, n| m.intero(8, *n))
}

fn nodo(tipo: &str, entra: &[String], esce: &str, attributi: &[Messaggio]) -> Messaggio {
    let m = entra
        .iter()
        .fold(Messaggio::default(), |m, e| m.testo(1, e))
        .testo(2, esce)
        .testo(3, esce)
        .testo(4, tipo);
    attributi.iter().fold(m, |m, a| m.dentro(5, a))
}

/// A picture: its name and size.
fn quadro(nome: &str, forma: [usize; 4]) -> Messaggio {
    let forma = forma.iter().fold(Messaggio::default(), |m, n| {
        m.dentro(1, &Messaggio::default().intero(1, *n as u64))
    });
    let tensore = Messaggio::default().intero(1, 1).dentro(2, &forma);
    Messaggio::default()
        .testo(1, nome)
        .dentro(2, &Messaggio::default().dentro(1, &tensore))
}

struct Grafo {
    nodi: Vec<Messaggio>,
    pesi: Vec<Messaggio>,
}

impl Grafo {
    /// Keeps `v` in half precision, and gives the name it has in full.
    fn pesi(&mut self, nome: String, forma: &[usize], v: &[f32]) -> String {
        let b: Vec<u8> = v
            .iter()
            .flat_map(|v| f16::from_f32(*v).to_le_bytes())
            .collect();
        let mezzo = format!("{nome}m");
        let m = forma
            .iter()
            .fold(Messaggio::default(), |m, n| m.intero(1, *n as u64))
            .intero(2, 10)
            .testo(8, &mezzo)
            .bytes(9, &b);
        self.pesi.push(m);
        let tipo = Messaggio::default()
            .testo(1, "to")
            .intero(3, 1)
            .intero(20, 2);
        self.nodi.push(nodo("Cast", &[mezzo], &nome, &[tipo]));
        nome
    }
}

/// `rete` for pictures of `w` × `h`, as an ONNX file.
pub(crate) fn scrivi(rete: &Rete, w: usize, h: usize) -> Vec<u8> {
    let mut g = Grafo {
        nodi: Vec::new(),
        pesi: Vec::new(),
    };
    let nome = |t: usize| format!("t{t}");
    let mut misure = vec![(w, h, rete.canali)];
    let ultimo = rete.strati.len();
    for (i, s) in rete.strati.iter().enumerate() {
        let (sw, sh, _) = misure[s.da];
        let mut entra = nome(s.da);
        if let Some(p) = s.piu {
            let o = format!("s{i}");
            g.nodi.push(nodo("Add", &[entra, nome(p)], &o, &[]));
            entra = o;
        }
        let k = s.lato;
        let doppia = s.misura == Misura::Doppia;
        let forma = if doppia {
            [s.entrano, s.escono, k, k]
        } else {
            [s.escono, s.entrano, k, k]
        };
        let mut ingressi = vec![entra, g.pesi(format!("w{i}"), &forma, &s.pesi)];
        if !s.scarti.is_empty() {
            ingressi.push(g.pesi(format!("b{i}"), &[s.escono], &s.scarti));
        }
        let (tipo, passo, bordo) = match s.misura {
            Misura::Pari => ("Conv", 1, (k / 2) as u64),
            Misura::Meta => ("Conv", 2, 0),
            Misura::Doppia => ("ConvTranspose", 2, 0),
        };
        let attributi = [
            interi("kernel_shape", &[k as u64; 2]),
            interi("strides", &[passo; 2]),
            interi("pads", &[bordo; 4]),
        ];
        // The steps after the convolution, the last of which gives the layer's result.
        let mut dopo: Vec<(&str, Option<String>, Vec<Messaggio>)> = Vec::new();
        match s.pendenze.as_slice() {
            [] => {}
            [0.0] => dopo.push(("Relu", None, Vec::new())),
            v => {
                let forma = [v.len(), 1, 1];
                dopo.push((
                    "PRelu",
                    Some(g.pesi(format!("p{i}"), &forma, v)),
                    Vec::new(),
                ));
            }
        }
        if let Some(t) = s.somma {
            dopo.push(("Add", Some(nome(t)), Vec::new()));
        }
        let passi = dopo.len();
        let esce = |n: usize| {
            if n == passi {
                nome(i + 1)
            } else {
                format!("c{i}_{n}")
            }
        };
        g.nodi.push(nodo(tipo, &ingressi, &esce(0), &attributi));
        for (n, (tipo, altro, attributi)) in dopo.into_iter().enumerate() {
            let ingressi: Vec<String> = std::iter::once(esce(n)).chain(altro).collect();
            g.nodi.push(nodo(tipo, &ingressi, &esce(n + 1), &attributi));
        }
        misure.push(match s.misura {
            Misura::Pari => (sw, sh, s.escono),
            Misura::Meta => (sw / 2, sh / 2, s.escono),
            Misura::Doppia => (sw * 2, sh * 2, s.escono),
        });
    }
    let (ow, oh, oc) = misure[ultimo];
    let grafo = g
        .nodi
        .iter()
        .fold(Messaggio::default(), |m, n| m.dentro(1, n))
        .testo(2, "kroma");
    let grafo = g
        .pesi
        .iter()
        .fold(grafo, |m, p| m.dentro(5, p))
        .dentro(11, &quadro(&nome(0), [1, rete.canali, h, w]))
        .dentro(12, &quadro(&nome(ultimo), [1, oc, oh, ow]));
    Messaggio::default()
        .intero(1, 8)
        .testo(2, "kroma")
        .dentro(7, &grafo)
        .dentro(8, &Messaggio::default().intero(2, 17))
        .0
}
