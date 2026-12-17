// From the camera's sensor data to scene-linear Rec.709, once per opened photo.
//
// Input: the normalised sensor plane (r32float, 0 black … 1 white), one sample per pixel
// through the CFA pattern, or three (rgba32float) for linear RAW.
// Output: rgba16float, linear Rec.709, oriented, at the preview size; the develop kernel
// reads it on every edit.
//
//   pieno:    full resolution. Bayer: Malvar–He–Cutler 5×5 (high-quality linear
//             interpolation, 2004). Other patterns (X-Trans): mean of same-colour
//             neighbours in 3×3, 5×5 if needed.
//   ridotto:  smaller output: every output pixel averages each colour over the block of
//             photosites under it (no interpolation, no aliasing).
//   lineare:  three samples per pixel already.
//
// Then: as-shot white balance, highlights clipped to neutral, camera → Rec.709 matrix,
// baseline exposure.

struct Params {
    // Source (sensor) size and output size.
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    // CFA period; scale = photosites per output pixel along each axis (ridotto).
    cfa_w: u32,
    cfa_h: u32,
    scala: u32,
    // EXIF orientation 1–8; bayer: 1 when the pattern is 2×2 RGGB-like.
    orientamento: u32,
    bayer: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
    bilanciamento: vec4<f32>,   // rgb multipliers, w = exposure gain
    m0: vec4<f32>,              // camera → Rec.709, rows
    m1: vec4<f32>,
    m2: vec4<f32>,
    cfa: array<vec4<u32>, 9>,   // up to 6×6 colour indices, 4 per vec4
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> p: Params;

fn colore(x: i32, y: i32) -> u32 {
    let cx = u32(x) % p.cfa_w;
    let cy = u32(y) % p.cfa_h;
    let i = cy * p.cfa_w + cx;
    return p.cfa[i / 4u][i % 4u];
}

fn campione(x: i32, y: i32) -> f32 {
    let cx = clamp(x, 0, i32(p.src_w) - 1);
    let cy = clamp(y, 0, i32(p.src_h) - 1);
    return textureLoad(src, vec2<i32>(cx, cy), 0).r;
}

// Output pixel → source pixel (top-left of its block), undoing the EXIF orientation.
fn sorgente(o: vec2<u32>, w: u32, h: u32) -> vec2<u32> {
    // w, h: the unrotated output-grid size (source / scala).
    switch p.orientamento {
        case 2u: { return vec2<u32>(w - 1u - o.x, o.y); }
        case 3u: { return vec2<u32>(w - 1u - o.x, h - 1u - o.y); }
        case 4u: { return vec2<u32>(o.x, h - 1u - o.y); }
        case 5u: { return vec2<u32>(o.y, o.x); }
        case 6u: { return vec2<u32>(o.y, h - 1u - o.x); }
        case 7u: { return vec2<u32>(w - 1u - o.y, h - 1u - o.x); }
        case 8u: { return vec2<u32>(w - 1u - o.y, o.x); }
        default: { return o; }
    }
}

// Malvar–He–Cutler: the missing colours at a Bayer site from a 5×5 neighbourhood.
fn mhc(x: i32, y: i32) -> vec3<f32> {
    let c = colore(x, y);
    let v = campione(x, y);
    // Neighbours.
    let n = campione(x, y - 1);
    let s = campione(x, y + 1);
    let w = campione(x - 1, y);
    let e = campione(x + 1, y);
    let nn = campione(x, y - 2);
    let ss = campione(x, y + 2);
    let ww = campione(x - 2, y);
    let ee = campione(x + 2, y);
    let nw = campione(x - 1, y - 1);
    let ne = campione(x + 1, y - 1);
    let sw = campione(x - 1, y + 1);
    let se = campione(x + 1, y + 1);

    // Green at a red or blue site.
    let g_rb = (4.0 * v + 2.0 * (n + s + w + e) - (nn + ss + ww + ee)) / 8.0;
    // Red/blue at a green site, colour in the row (horizontal) or in the column.
    let rb_g_riga = (5.0 * v + 4.0 * (w + e) - (ww + ee) - (nw + ne + sw + se) + 0.5 * (nn + ss)) / 8.0;
    let rb_g_col = (5.0 * v + 4.0 * (n + s) - (nn + ss) - (nw + ne + sw + se) + 0.5 * (ww + ee)) / 8.0;
    // Red at a blue site or blue at a red site.
    let rb_rb = (6.0 * v + 2.0 * (nw + ne + sw + se) - 1.5 * (nn + ss + ww + ee)) / 8.0;

    if (c == 1u) {
        // Green site: which colour shares the row?
        let in_riga = colore(x + 1, y);
        let r = select(rb_g_col, rb_g_riga, in_riga == 0u);
        let b = select(rb_g_col, rb_g_riga, in_riga == 2u);
        return vec3<f32>(r, v, b);
    }
    if (c == 0u) {
        return vec3<f32>(v, g_rb, rb_rb);
    }
    return vec3<f32>(rb_rb, g_rb, v);
}

// Mean of same-colour samples around (x, y), radius 1, then 2 for a missing colour.
fn vicini(x: i32, y: i32) -> vec3<f32> {
    var somma = vec3<f32>(0.0);
    var conta = vec3<f32>(0.0);
    for (var r = 1; r <= 2; r++) {
        for (var dy = -r; dy <= r; dy++) {
            for (var dx = -r; dx <= r; dx++) {
                let c = colore(x + dx, y + dy);
                somma[c] += campione(x + dx, y + dy);
                conta[c] += 1.0;
            }
        }
        if (all(conta > vec3<f32>(0.0))) {
            break;
        }
    }
    // The site's own colour is exact.
    let c = colore(x, y);
    var rgb = somma / max(conta, vec3<f32>(1.0));
    rgb[c] = campione(x, y);
    return rgb;
}

// Mean of each colour over the scala × scala block at (x0, y0).
fn blocco(x0: i32, y0: i32) -> vec3<f32> {
    var somma = vec3<f32>(0.0);
    var conta = vec3<f32>(0.0);
    let k = i32(p.scala);
    for (var dy = 0; dy < k; dy++) {
        for (var dx = 0; dx < k; dx++) {
            let c = colore(x0 + dx, y0 + dy);
            somma[c] += campione(x0 + dx, y0 + dy);
            conta[c] += 1.0;
        }
    }
    return somma / max(conta, vec3<f32>(1.0));
}

fn finisci(o: vec2<u32>, cam: vec3<f32>) {
    // White balance, then clip to the lowest channel's white so blown highlights stay
    // neutral instead of turning magenta.
    let wb = p.bilanciamento.rgb;
    let limite = min(wb.r, min(wb.g, wb.b));
    let c = min(cam * wb, vec3<f32>(limite));
    let rgb = vec3<f32>(dot(p.m0.xyz, c), dot(p.m1.xyz, c), dot(p.m2.xyz, c));
    let out = max(rgb * p.bilanciamento.w, vec3<f32>(0.0));
    textureStore(dst, vec2<i32>(o), vec4<f32>(out, 1.0));
}

fn griglia() -> vec2<u32> {
    // The unrotated output grid: source / scala.
    return vec2<u32>(p.src_w / max(p.scala, 1u), p.src_h / max(p.scala, 1u));
}

@compute @workgroup_size(16, 16, 1)
fn pieno(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.dst_w || gid.y >= p.dst_h) {
        return;
    }
    let s = sorgente(gid.xy, p.src_w, p.src_h);
    let x = i32(s.x);
    let y = i32(s.y);
    var cam: vec3<f32>;
    if (p.bayer == 1u) {
        cam = mhc(x, y);
    } else {
        cam = vicini(x, y);
    }
    finisci(gid.xy, cam);
}

@compute @workgroup_size(16, 16, 1)
fn ridotto(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.dst_w || gid.y >= p.dst_h) {
        return;
    }
    let g = griglia();
    let b = sorgente(gid.xy, g.x, g.y);
    finisci(gid.xy, blocco(i32(b.x * p.scala), i32(b.y * p.scala)));
}

@compute @workgroup_size(16, 16, 1)
fn lineare(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.dst_w || gid.y >= p.dst_h) {
        return;
    }
    let g = griglia();
    let b = sorgente(gid.xy, g.x, g.y);
    var somma = vec3<f32>(0.0);
    let k = i32(max(p.scala, 1u));
    for (var dy = 0; dy < k; dy++) {
        for (var dx = 0; dx < k; dx++) {
            let q = vec2<i32>(i32(b.x * u32(k)) + dx, i32(b.y * u32(k)) + dy);
            somma += textureLoad(src, clamp(q, vec2<i32>(0), vec2<i32>(i32(p.src_w) - 1, i32(p.src_h) - 1)), 0).rgb;
        }
    }
    finisci(gid.xy, somma / f32(k * k));
}
