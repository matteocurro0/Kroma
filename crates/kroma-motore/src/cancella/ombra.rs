//! The shadow of what is erased, which would stay on the ground by itself: where, next to the
//! foot of a thing, the same surface goes on with less light.

/// Side of the grid it is looked for on.
pub(super) const K: usize = 192;
/// Light, of what the surface around gets, under which it is a shadow, and under which it is
/// something black.
const SCURO: f32 = 0.74;
const NERO: f32 = 0.04;
/// How far the colour of a shadow is from that of its surface at most: the sky makes it bluer.
const TINTA: f32 = 0.42;

/// What of `px` (linear, `K × K`) is the shadow of `cosa`, if it has one.
pub(super) fn ombra(px: &[[f32; 3]], cosa: &[bool]) -> Option<Vec<bool>> {
    let quanta = cosa.iter().filter(|c| **c).count();
    let (alto, basso) = (
        cosa.iter().position(|c| *c)? / K,
        cosa.iter().rposition(|c| *c)? / K,
    );
    let px = sfoca(px);
    let luce: Vec<f32> = px
        .iter()
        .map(|p| 0.26 * p[0] + 0.68 * p[1] + 0.06 * p[2] + 1e-4)
        .collect();
    let tinta: Vec<[f32; 2]> = px
        .iter()
        .map(|p| [(p[0] + 2e-3) / (p[1] + 2e-3), (p[2] + 2e-3) / (p[1] + 2e-3)].map(f32::ln))
        .collect();
    // Its rim is a mix of it and of what is behind.
    let suo = allarga(cosa, 2);
    let scuro = scure(&luce, &tinta, &suo);
    // From the lower part of its outline, as far as the dark goes.
    let piede = alto + (basso - alto) * 55 / 100;
    let vicino = allarga(cosa, 5);
    let mut presa = vec![false; K * K];
    let mut coda: Vec<usize> = (piede * K..K * K)
        .filter(|i| vicino[*i] && scuro[*i])
        .collect();
    for i in &coda {
        presa[*i] = true;
    }
    while let Some(i) = coda.pop() {
        let (x, y) = (i % K, i / K);
        let attorno = [
            (x > 0).then(|| i - 1),
            (x + 1 < K).then_some(i + 1),
            (y > 0).then(|| i - K),
            (y + 1 < K).then_some(i + K),
        ];
        for j in attorno.into_iter().flatten() {
            if scuro[j] && !presa[j] {
                presa[j] = true;
                coda.push(j);
            }
        }
    }
    let n = presa.iter().filter(|p| **p).count();
    let fuori = (0..K * K)
        .filter(|i| presa[*i] && (i % K == 0 || i % K == K - 1 || i / K == 0 || i / K == K - 1))
        .count();
    // A speck, a whole dark side of the photo, or the gaps of a meadow are no shadow.
    if n < quanta / 60 + 12 || n > quanta * 5 / 2 || fuori > K / 5 {
        return None;
    }
    // It lies at the foot of the thing. What stands up beside it is something else, and what goes
    // from black to light too.
    let su = (0..K * K)
        .filter(|i| presa[*i] && i / K + (basso - alto) / 6 < basso)
        .count();
    let mut r: Vec<f32> = (0..K * K).filter(|i| presa[*i]).map(|i| luce[i]).collect();
    r.sort_by(f32::total_cmp);
    if su * 2 > n || r[(n - 1) * 85 / 100] > r[(n - 1) * 15 / 100] * 5.5 {
        return None;
    }
    let chiusa = stringi(&allarga(&presa, 3), 3);
    let piena = chiusa.iter().filter(|p| **p).count();
    (n * 10 > piena * 6).then(|| allarga(&chiusa, 2))
}

/// Where there is less light than the same surface gets nearby.
fn scure(luce: &[f32], tinta: &[[f32; 2]], suo: &[bool]) -> Vec<bool> {
    // Once every few cells: it changes slowly.
    const PASSO: usize = 6;
    const RAGGIO: usize = K / 5;
    let m = K / PASSO;
    let intorno: Vec<Option<(f32, [f32; 2])>> = (0..m * m)
        .map(|i| {
            let (cx, cy) = (i % m * PASSO + PASSO / 2, i / m * PASSO + PASSO / 2);
            let mut v: Vec<(f32, usize)> = Vec::new();
            for y in (cy.saturating_sub(RAGGIO)..(cy + RAGGIO).min(K)).step_by(3) {
                for x in (cx.saturating_sub(RAGGIO)..(cx + RAGGIO).min(K)).step_by(3) {
                    let j = y * K + x;
                    if !suo[j] {
                        v.push((luce[j], j));
                    }
                }
            }
            if v.len() < 30 {
                return None;
            }
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            let chiara = v[v.len() * 7 / 10].0;
            // The colour of what is lit as much.
            let pari: Vec<usize> = v
                .iter()
                .filter(|x| (x.0 / chiara - 1.0).abs() < 0.2)
                .map(|x| x.1)
                .collect();
            let n = pari.len().max(1) as f32;
            let t = pari.iter().fold([0.0; 2], |t, j| {
                [t[0] + tinta[*j][0] / n, t[1] + tinta[*j][1] / n]
            });
            Some((chiara, t))
        })
        .collect();
    (0..K * K)
        .map(|i| {
            if suo[i] {
                return false;
            }
            let c = (i / K / PASSO).min(m - 1) * m + (i % K / PASSO).min(m - 1);
            intorno[c].is_some_and(|(chiara, t)| {
                let r = luce[i] / chiara;
                let d = (tinta[i][0] - t[0]).hypot(tinta[i][1] - t[1]);
                r > NERO && r < SCURO && d < TINTA
            })
        })
        .collect()
}

fn sfoca(px: &[[f32; 3]]) -> Vec<[f32; 3]> {
    (0..K * K)
        .map(|i| {
            let (x, y) = (i % K, i / K);
            let (mut s, mut n) = ([0.0; 3], 0.0);
            for b in y.saturating_sub(1)..=(y + 1).min(K - 1) {
                for a in x.saturating_sub(1)..=(x + 1).min(K - 1) {
                    for c in 0..3 {
                        s[c] += px[b * K + a][c];
                    }
                    n += 1.0;
                }
            }
            s.map(|v| v / n)
        })
        .collect()
}

/// `v` grown by `r` cells around.
fn allarga(v: &[bool], r: usize) -> Vec<bool> {
    let righe: Vec<bool> = (0..K * K)
        .map(|i| {
            let (x, y) = (i % K, i / K);
            (x.saturating_sub(r)..=(x + r).min(K - 1)).any(|a| v[y * K + a])
        })
        .collect();
    (0..K * K)
        .map(|i| {
            let (x, y) = (i % K, i / K);
            (y.saturating_sub(r)..=(y + r).min(K - 1)).any(|b| righe[b * K + x])
        })
        .collect()
}

fn stringi(v: &[bool], r: usize) -> Vec<bool> {
    let no: Vec<bool> = v.iter().map(|x| !x).collect();
    allarga(&no, r).into_iter().map(|x| !x).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box on a floor, its shadow to the right, and a dark door far from it.
    fn scena(ombra: f32) -> (Vec<[f32; 3]>, Vec<bool>, impl Fn(usize, usize) -> bool) {
        let sua = |x: usize, y: usize| (100..140).contains(&x) && (110..130).contains(&y);
        let scatola = |x: usize, y: usize| (70..100).contains(&x) && (60..130).contains(&y);
        let mut px = vec![[0.0; 3]; K * K];
        for (i, p) in px.iter_mut().enumerate() {
            let (x, y) = (i % K, i / K);
            let trama = 1.0 + 0.08 * ((x * 7 + y * 13) % 11) as f32 / 11.0;
            *p = [0.5, 0.4, 0.3].map(|v| v * trama);
            if (10..30).contains(&x) && (30..90).contains(&y) {
                *p = [0.05, 0.04, 0.03];
            }
            if sua(x, y) {
                *p = [p[0] * ombra * 0.9, p[1] * ombra, p[2] * ombra * 1.15];
            }
            if scatola(x, y) {
                *p = [0.1, 0.2, 0.7];
            }
        }
        let cosa = (0..K * K).map(|i| scatola(i % K, i / K)).collect();
        (px, cosa, sua)
    }

    #[test]
    fn the_shadow_goes_with_the_thing() {
        let (px, cosa, sua) = scena(0.4);
        let o = ombra(&px, &cosa).expect("has a shadow");
        let (mut giuste, mut altre, mut tutte) = (0, 0, 0);
        for i in 0..K * K {
            let s = sua(i % K, i / K);
            tutte += usize::from(s);
            giuste += usize::from(s && o[i]);
            altre += usize::from(!s && !cosa[i] && o[i]);
        }
        assert!(giuste * 100 > tutte * 97, "{giuste} of {tutte}");
        assert!(altre < tutte / 2, "{altre} more than {tutte}");
        assert!(!o[60 * K + 20], "the door stays");
    }

    #[test]
    fn who_stands_beside_it_stays() {
        let (mut px, cosa, _) = scena(1.0);
        for y in 75..132 {
            for x in 104..125 {
                px[y * K + x] = [0.1, 0.08, 0.06];
            }
        }
        assert!(ombra(&px, &cosa).is_none());
    }

    #[test]
    fn what_has_no_shadow_is_left_alone() {
        let (px, cosa, _) = scena(1.0);
        assert!(ombra(&px, &cosa).is_none());
        assert!(ombra(&px, &vec![false; K * K]).is_none());
    }
}
