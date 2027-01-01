//! Kroma: a shallow depth of field from a depth map ([`lightcraft_develop::LensBlur::depth`]).
//!
//! As with a lens, a pixel is as blurred as it is far from what is in focus, in front of it as
//! behind it (the map holds nearness, the inverse of distance, and a lens' circle of confusion
//! grows linearly with that). What is behind never takes light from what is sharp in front of it;
//! what is in front spreads over it, and where it thins out what was behind is filled in from
//! around.
//!
//! 1. [`near_plane`]: the map brought to the output, on a grid of its own, through the crop and the
//!    lens corrections. It is the same for the CPU and the GPU.
//! 2. [`circles`]: each pixel's circle, signed (behind −, in front +). The map is coarser than the
//!    photo: a pixel takes the depth of those around it that have its colour, so edges fall on the
//!    photo's.
//! 3. [`level`]: [`LEVELS`] blurs of growing radius, each on a grid coarse enough that its disc
//!    spans about [`CELLS`] cells, with the opening's shape ([`taps`]).
//! 4. [`mix`]: each pixel between the two levels around its circle, and what is in front over it.
//!
//! It runs on the scene-linear image, where [`crate::lens_blur`] does. `lightcraft-gpu`'s
//! `bokeh.wgsl` does the same calculation: change them together.

use lightcraft_develop::{DevelopSettings, Iris, LensBlur};
use lightcraft_geom::Point;
use lightcraft_raster::Rgb32f;

use crate::for_rows;
use crate::geometry::Frame;
use crate::lens_blur::{level_grid, smooth};
use crate::masks::SegGrid;

/// The largest circle (amount 100), as a fraction of the long edge.
pub const MAX_RADIUS: f64 = 0.04;
/// How far from the focus, in nearness, the blur is full.
const FULL: f32 = 0.6;
/// Blurs the circles are interpolated between.
pub const LEVELS: usize = 4;
/// Radius, in grid cells, a level's disc works at.
const CELLS: f32 = 8.0;
/// Most cells of a level.
const MAX_CELLS: usize = 1_500_000;
/// Weight of what a level leaves out, so that it is defined everywhere.
pub const LEAST: f32 = 1e-4;
/// How much brighter the highlights spread at boost 100.
pub const GAIN: f32 = 4.0;
/// Colours this far apart (squared, see [`tone`]) don't share their depth.
pub const COLOUR: f32 = 0.004;

/// What [`circles`] and the blurs work with.
#[derive(Clone, Debug)]
pub struct Params {
    /// The largest circle's radius, output pixels.
    pub radius: f32,
    /// What is in focus, 0 (far) … 1 (near), and how much nearness around it is sharp too.
    pub focus: f32,
    pub range: f32,
    /// 0…1.
    pub boost: f32,
    pub cat_eye: f32,
    /// The middle of the whole photo in this output, and half its diagonal (pixels).
    pub centre: (f32, f32),
    pub half: f32,
    /// Distance between the samples of the map a pixel chooses from (pixels; 0: it takes its own).
    pub gap: f32,
    /// Where pixel (0, 0) sits in the whole output.
    pub origin: (usize, usize),
}

/// The map on the output: one value every `step` pixels, on the whole output's cells.
#[derive(Clone, Debug)]
pub struct Near {
    pub step: usize,
    pub shift: (usize, usize),
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

/// Whether `s` blurs by depth.
pub fn active(s: &DevelopSettings) -> bool {
    let b = &s.lens_blur;
    b.depth.is_some() && b.enabled && b.amount.is_finite() && b.amount > 0.0 && s.section_enabled("lensBlur")
}

fn unit(v: f64) -> f32 {
    if v.is_finite() { (v / 100.0).clamp(-1.0, 1.0) as f32 } else { 0.0 }
}

fn radius_px(s: &DevelopSettings, px_per_long: f64) -> f32 {
    let r = f64::from(unit(s.lens_blur.amount).max(0.0)) * MAX_RADIUS * px_per_long;
    if active(s) && r.is_finite() { r as f32 } else { 0.0 }
}

/// How far a pixel reads (output pixels).
pub fn reach_px(s: &DevelopSettings, px_per_long: f64) -> f32 {
    let r = radius_px(s, px_per_long);
    if r <= 0.0 { 0.0 } else { r + cell_px(s, px_per_long) * 2.0 }
}

/// A cell of the stored map, in output pixels.
fn cell_px(s: &DevelopSettings, px_per_long: f64) -> f32 {
    let side = s.lens_blur.depth.as_ref().map_or(1, |d| d.side.max(1));
    (px_per_long / f64::from(side)) as f32
}

/// What [`apply`] reads from `s`.
pub fn key(s: &DevelopSettings) -> u64 {
    use std::hash::{Hash, Hasher};
    if !active(s) {
        return 0;
    }
    let b = &s.lens_blur;
    let mut h = std::hash::DefaultHasher::new();
    if let Some(d) = &b.depth {
        (d.side, &d.data).hash(&mut h);
    }
    [b.amount, b.focal_distance, b.focal_range, b.boost, b.rim, b.cat_eye].map(f64::to_bits).hash(&mut h);
    b.iris.hash(&mut h);
    h.finish().max(1)
}

/// The parameters for an output of `w × h`; `None` when there is nothing to blur.
pub fn params(s: &DevelopSettings, frame: &Frame, w: usize, h: usize, px_per_long: f64) -> Option<Params> {
    let radius = radius_px(s, px_per_long);
    if radius < 0.5 || w == 0 || h == 0 {
        return None;
    }
    let b = &s.lens_blur;
    let at = |v: f64| if v.is_finite() && v > 0.0 { v.round() as usize } else { 0 };
    let c = frame.norm_to_out(w, h).apply(Point::new(0.5, 0.5));
    let cell = cell_px(s, px_per_long);
    Some(Params {
        radius,
        focus: unit(b.focal_distance).max(0.0),
        range: 0.5 * unit(b.focal_range).max(0.0),
        boost: unit(b.boost).max(0.0),
        cat_eye: unit(b.cat_eye).max(0.0),
        centre: (c.x as f32, c.y as f32),
        half: (0.5 * px_per_long * frame.ow.hypot(frame.oh) / frame.ow.max(frame.oh).max(1e-9)).max(1.0) as f32,
        gap: if cell < 1.5 { 0.0 } else { 0.6 * cell },
        origin: frame.view.map_or((0, 0), |v| (at(v.x), at(v.y))),
    })
}

/// The map of `s` on the output (see [`Near`]); `None` when it is damaged.
pub fn near_plane(s: &DevelopSettings, frame: &Frame, w: usize, h: usize, px_per_long: f64, origin: (usize, usize)) -> Option<Near> {
    let map = SegGrid::new(s.lens_blur.depth.as_ref()?)?;
    let step = ((cell_px(s, px_per_long) / 2.0) as usize).max(1);
    let shift = (origin.0 % step, origin.1 % step);
    let (gw, gh) = ((w + shift.0).div_ceil(step) + 1, (h + shift.1).div_ceil(step) + 1);
    // (the map was made from the photo before the lens corrections)
    let to = frame.for_mask(true).out_to_mask(w, h);
    let mut data = vec![0f32; gw * gh];
    for_rows(&mut data, gw, |y, row| {
        for (x, v) in row.iter_mut().enumerate() {
            let p = Point::new((x * step) as f64 - shift.0 as f64, (y * step) as f64 - shift.1 as f64);
            let n = to.apply(p);
            let n = Point::new(n.x.clamp(0.0, 1.0), n.y.clamp(0.0, 1.0));
            *v = (map.logit(n) / LensBlur::NEAR).clamp(-1.0, 1.0) * 0.5 + 0.5;
        }
    });
    Some(Near { step, shift, w: gw, h: gh, data })
}

impl Near {
    /// The nearness at output position (`x`, `y`) (pixel centres at `+ 0.5`).
    fn at(&self, x: f32, y: f32) -> f32 {
        let s = self.step as f32;
        let fx = ((x + self.shift.0 as f32) / s).clamp(0.0, (self.w - 1) as f32);
        let fy = ((y + self.shift.1 as f32) / s).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let v = |x: usize, y: usize| self.data[y * self.w + x];
        let top = v(x0, y0) + (v(x1, y0) - v(x0, y0)) * tx;
        let bot = v(x0, y1) + (v(x1, y1) - v(x0, y1)) * tx;
        top + (bot - top) * ty
    }
}

/// A colour as [`circles`] compares it: dark and bright differences count alike.
fn tone(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| {
        let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
        v / (v + 0.18)
    })
}

/// Each pixel's circle as a share of the largest: behind the focus −1…0, in front 0…1.
pub fn circles(img: &Rgb32f, near: &Near, p: &Params) -> Vec<f32> {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0f32; w * h];
    for_rows(&mut out, w, |y, row| {
        for (x, v) in row.iter_mut().enumerate() {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = if p.gap <= 0.0 {
                near.at(cx, cy)
            } else {
                let me = tone(img.data[y * w + x]);
                let (mut sum, mut t) = (0.0, 0.0);
                for j in -2..=2 {
                    for i in -2..=2 {
                        let qx = (cx + i as f32 * p.gap).clamp(0.5, w as f32 - 0.5);
                        let qy = (cy + j as f32 * p.gap).clamp(0.5, h as f32 - 0.5);
                        let c = tone(img.data[qy as usize * w + qx as usize]);
                        let far = (0..3).map(|k| (c[k] - me[k]) * (c[k] - me[k])).sum::<f32>();
                        let k = (-far / COLOUR - 0.25 * (i * i + j * j) as f32).exp();
                        sum += k * near.at(qx, qy);
                        t += k;
                    }
                }
                sum / t
            };
            let off = d - p.focus;
            *v = ((off.abs() - p.range).max(0.0) / FULL).min(1.0).copysign(off);
        }
    });
    out
}

/// One blur's grid.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// Radius of its disc, cells.
    pub rho: f32,
    /// Pixels per cell.
    pub f: usize,
    pub shift: (usize, usize),
    pub w: usize,
    pub h: usize,
}

/// The grid of level `k` (1…[`LEVELS`]) for an output of `w × h`.
pub fn grid(k: usize, w: usize, h: usize, p: &Params) -> Grid {
    let r = p.radius * k as f32 / LEVELS as f32;
    let (mut f, mut shift, mut lw, mut lh) = level_grid(w, h, r * 8.0 / CELLS, p.origin);
    while lw * lh > MAX_CELLS {
        f += 1;
        shift = (p.origin.0 % f, p.origin.1 % f);
        (lw, lh) = ((w + shift.0).div_ceil(f), (h + shift.1).div_ceil(f));
    }
    Grid { rho: r / f as f32, f, shift, w: lw, h: lh }
}

/// Whether (`x`, `y`), from −1 to 1, is inside the opening, and how bright it is there.
fn opening(iris: Iris, rim: f32, x: f32, y: f32) -> f32 {
    let (x, y) = match iris {
        Iris::Oval => (x / 0.62, y),
        _ => (x, y),
    };
    let r = x.hypot(y);
    // how far towards the edge, 1 on it
    let t = match iris {
        Iris::Pentagon | Iris::Hexagon | Iris::Octagon => {
            let n = match iris {
                Iris::Pentagon => 5.0,
                Iris::Hexagon => 6.0,
                _ => 8.0f32,
            };
            let side = std::f32::consts::TAU / n;
            let a = (x.atan2(-y) + 0.2).rem_euclid(side) - side / 2.0;
            // (blades are a little curved)
            let straight = r * a.cos() / (side / 2.0).cos();
            0.85 * straight + 0.15 * r
        }
        _ => r,
    };
    if t > 1.0 {
        return 0.0;
    }
    let hole = if iris == Iris::Ring { smooth(0.5, 0.62, t) } else { 1.0 };
    let edge = if rim > 0.0 { 1.0 + 4.0 * rim * smooth(0.7, 0.95, t) } else { (1.0 - t * t).max(0.0).powf(-1.6 * rim) };
    hole * edge
}

/// The cells a disc of `rho` cells gathers, `[dx, dy, weight, 0]` each.
pub fn taps(iris: Iris, rim: f64, rho: f32) -> Vec<[f32; 4]> {
    const N: i32 = 6;
    let n = rho.max(0.0).ceil() as i32;
    let rho = rho.max(0.05);
    let rim = unit(rim);
    let mut out = Vec::new();
    for j in -n..=n {
        for i in -n..=n {
            let mut v = 0.0;
            for b in 0..N {
                for a in 0..N {
                    let (x, y) = (i as f32 + (a as f32 + 0.5) / N as f32 - 0.5, j as f32 + (b as f32 + 0.5) / N as f32 - 0.5);
                    v += opening(iris, rim, x / rho, y / rho);
                }
            }
            if v > 0.0 {
                out.push([i as f32, j as f32, v / (N * N) as f32, 0.0]);
            }
        }
    }
    if out.is_empty() {
        out.push([0.0, 0.0, 1.0, 0.0]);
    }
    out
}

/// What a cell of a blur holds: what is behind (light and weight), what is in front, and what
/// fills in behind it.
type Cell = [[f32; 4]; 3];

/// Level `k`'s share of a pixel whose circle is `c`: behind, in front, filling.
fn shares(k: usize, c: f32) -> [f32; 3] {
    let n = LEVELS as f32;
    let behind = LEAST + smooth((k - 1) as f32 / n, k as f32 / n, -c);
    let front = (1.0 - (c.max(0.0) * n - k as f32).abs()).max(0.0);
    [behind, front, LEAST + 1.0 - smooth(0.0, 0.25, c.max(0.0) * n)]
}

/// Level `k`, blurred.
pub fn level(img: &Rgb32f, coc: &[f32], k: usize, p: &Params, taps: &[[f32; 4]]) -> (Grid, Vec<Cell>) {
    let (w, h) = (img.width, img.height);
    let g = grid(k, w, h, p);
    let mut cells = vec![[[0f32; 4]; 3]; g.w * g.h];
    for_rows(&mut cells, g.w, |cy, row| {
        let ys = (cy * g.f).saturating_sub(g.shift.1)..((cy + 1) * g.f - g.shift.1).min(h);
        for (cx, cell) in row.iter_mut().enumerate() {
            let xs = (cx * g.f).saturating_sub(g.shift.0)..((cx + 1) * g.f - g.shift.0).min(w);
            let mut n = 0.0;
            for y in ys.clone() {
                for x in xs.clone() {
                    let c = img.data[y * w + x].map(|v| if v.is_finite() { v } else { 0.0 });
                    let gain = 1.0 + GAIN * p.boost * smooth(0.5, 1.0, lightcraft_color::luminance_2020(c));
                    for (s, k) in cell.iter_mut().zip(shares(k, coc[y * w + x])) {
                        *s = [s[0] + c[0] * gain * k, s[1] + c[1] * gain * k, s[2] + c[2] * gain * k, s[3] + k];
                    }
                    n += 1.0;
                }
            }
            for s in cell.iter_mut() {
                *s = s.map(|v| v / f32::max(n, 1.0));
            }
        }
    });
    let mut out = vec![[[0f32; 4]; 3]; g.w * g.h];
    let f = g.f as f32;
    for_rows(&mut out, g.w, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            // away from the middle the lens' barrel cuts the disc
            let at = |v: usize, s: usize, c: f32| ((v as f32 + 0.5) * f - s as f32 - c) / p.half;
            let (lx, ly) = (0.6 * p.cat_eye * at(x, g.shift.0, p.centre.0), 0.6 * p.cat_eye * at(y, g.shift.1, p.centre.1));
            let mut t = 0.0;
            for &[dx, dy, wt, _] in taps {
                let (qx, qy) = (x as i32 + dx as i32, y as i32 + dy as i32);
                if qx < 0 || qy < 0 || qx >= g.w as i32 || qy >= g.h as i32 {
                    continue;
                }
                let mut k = wt;
                if p.cat_eye > 0.0 {
                    let (ux, uy) = (dx / g.rho, dy / g.rho);
                    let far = (ux - lx).hypot(uy - ly).max((ux + lx).hypot(uy + ly));
                    k *= 1.0 - smooth(0.95, 1.1, far);
                }
                t += k;
                let c = &cells[qy as usize * g.w + qx as usize];
                for (o, c) in o.iter_mut().zip(c) {
                    for (o, c) in o.iter_mut().zip(c) {
                        *o += k * c;
                    }
                }
            }
            for v in o.iter_mut().flatten() {
                *v /= f32::max(t, 1e-6);
            }
        }
    });
    (g, out)
}

/// Kind `i` of `cells` at pixel (`x`, `y`).
fn sample(g: &Grid, cells: &[Cell], i: usize, x: usize, y: usize) -> [f32; 4] {
    let f = g.f as f32;
    let fx = (((x + g.shift.0) as f32 + 0.5) / f - 0.5).clamp(0.0, (g.w - 1) as f32);
    let fy = (((y + g.shift.1) as f32 + 0.5) / f - 0.5).clamp(0.0, (g.h - 1) as f32);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1) = ((x0 + 1).min(g.w - 1), (y0 + 1).min(g.h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let v = |x: usize, y: usize| &cells[y * g.w + x][i];
    std::array::from_fn(|c| {
        let top = v(x0, y0)[c] + (v(x1, y0)[c] - v(x0, y0)[c]) * tx;
        let bot = v(x0, y1)[c] + (v(x1, y1)[c] - v(x0, y1)[c]) * tx;
        top + (bot - top) * ty
    })
}

fn light(v: [f32; 4]) -> [f32; 3] {
    let k = 1.0 / v[3].max(1e-9);
    [v[0] * k, v[1] * k, v[2] * k]
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

/// Puts the levels together into `img`.
fn mix(img: &mut Rgb32f, coc: &[f32], levels: &[(Grid, Vec<Cell>)]) {
    let w = img.width;
    for_rows(&mut img.data, w, |y, row| {
        for (x, px) in row.iter_mut().enumerate() {
            let t = coc[y * w + x] * LEVELS as f32;
            let sharp = *px;
            let back = if t < 0.0 {
                let k = (-t as usize).min(LEVELS - 1);
                let at = |k: usize| {
                    if k == 0 { sharp } else { light(sample(&levels[k - 1].0, &levels[k - 1].1, 0, x, y)) }
                };
                lerp(at(k), at(k + 1), (-t - k as f32).min(1.0))
            } else if t > 0.5 {
                let (g, c) = &levels[LEVELS - 1];
                lerp(sharp, light(sample(g, c, 2, x, y)), smooth(0.5, 1.0, t))
            } else {
                sharp
            };
            let mut front = [0f32; 4];
            for (g, c) in levels {
                let v = sample(g, c, 1, x, y);
                front = std::array::from_fn(|i| front[i] + v[i]);
            }
            let over = front[3].max(1.0);
            let open = 1.0 - front[3] / over;
            *px = std::array::from_fn(|i| back[i] * open + front[i] / over);
        }
    });
}

/// Blurs `img` (scene-linear, at output resolution) by its depth. Does nothing unless [`active`].
pub fn apply(img: &mut Rgb32f, s: &DevelopSettings, frame: &Frame, px_per_long: f64) {
    let (w, h) = (img.width, img.height);
    if img.data.len() != w * h {
        return;
    }
    let Some(p) = params(s, frame, w, h, px_per_long) else { return };
    let Some(near) = near_plane(s, frame, w, h, px_per_long, p.origin) else { return };
    let coc = circles(img, &near, &p);
    let levels: Vec<_> = (1..=LEVELS)
        .map(|k| {
            let t = taps(s.lens_blur.iris, s.lens_blur.rim, grid(k, w, h, &p).rho);
            level(img, &coc, k, &p, &t)
        })
        .collect();
    mix(img, &coc, &levels);
}
