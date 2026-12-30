//! The networks' layers on the GPU, against the same sums done plainly on the processor.

use lightcraft_gpu::rete::{Esecutore, Misura, Rete, Strato, sul_processore};

fn caso(n: usize, seme: u64) -> Vec<f32> {
    let mut s = seme | 1;
    (0..n)
        .map(|_| {
            s = s
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((s >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.4
        })
        .collect()
}

fn strato(da: usize, misura: Misura, lato: usize, entrano: usize, escono: usize) -> Strato {
    Strato {
        da,
        piu: None,
        somma: None,
        misura,
        lato,
        entrano,
        escono,
        pesi: caso(lato * lato * entrano * escono, (da * 7919 + escono) as u64),
        scarti: caso(escono, 99),
        pendenze: vec![],
    }
}

#[test]
fn the_gpu_gives_what_the_processor_gives() {
    let rete = Rete {
        canali: 3,
        strati: vec![
            Strato {
                pendenze: vec![0.0],
                ..strato(0, Misura::Pari, 3, 3, 16)
            },
            Strato {
                somma: Some(1),
                ..strato(1, Misura::Pari, 3, 16, 16)
            },
            strato(2, Misura::Meta, 2, 16, 72),
            Strato {
                pendenze: caso(72, 5),
                ..strato(3, Misura::Pari, 1, 72, 72)
            },
            Strato {
                piu: Some(3),
                ..strato(4, Misura::Doppia, 2, 72, 16)
            },
            Strato {
                piu: Some(1),
                ..strato(5, Misura::Pari, 3, 16, 6)
            },
        ],
    };
    let (w, h) = (22, 14);
    let img = caso(w * h * 3, 3);
    let e = match Esecutore::nuovo(&rete, w, h) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("no GPU: {e}");
            return;
        }
    };
    let atteso = sul_processore(&rete, w, h, &img);
    for _ in 0..2 {
        let dato = e.esegui(&img).expect("runs");
        assert_eq!(dato.len(), atteso.len());
        let peggio = dato
            .iter()
            .zip(&atteso)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(peggio < 1e-4, "{peggio}");
    }
    assert!(
        Esecutore::nuovo(&rete, 21, 14).is_err(),
        "it does not halve"
    );
}
