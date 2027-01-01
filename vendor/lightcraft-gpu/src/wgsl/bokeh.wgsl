// Kroma: depth of field from a depth map, the twin of `lightcraft_pipeline::bokeh` (change them
// together; that file explains it). Bindings: a (image), b (map or circles), l1…l4 (levels), dst.

const LEVELS: f32 = 4.0;
const FULL: f32 = 0.6;
const LEAST: f32 = 1e-4;
const GAIN: f32 = 4.0;
const COLOUR: f32 = 0.004;

fn rgb_at(i: u32) -> vec3<f32> {
    return vec3<f32>(a[3u * i], a[3u * i + 1u], a[3u * i + 2u]);
}

fn tone(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3<f32>(0.0));
    return v / (v + 0.18);
}

// The map at an output position. P from 2: width, height, step, shift.
fn near_at(p: vec2<f32>) -> f32 {
    let size = vec2<u32>(pu(2u), pu(3u));
    let f = clamp((p + vec2<f32>(f32(pu(5u)), f32(pu(6u)))) / f32(pu(4u)), vec2<f32>(0.0), vec2<f32>(size - 1u));
    let i = vec2<u32>(f);
    let j = min(i + 1u, size - 1u);
    let t = f - vec2<f32>(i);
    return mix(
        mix(b[i.y * size.x + i.x], b[i.y * size.x + j.x], t.x),
        mix(b[j.y * size.x + i.x], b[j.y * size.x + j.x], t.x),
        t.y,
    );
}

// Each pixel's circle. P: w, h, the map's (see `near_at`), gap, focus, range.
@compute @workgroup_size(16, 16)
fn bokeh_circles(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    let h = pu(1u);
    if (g.x >= w || g.y >= h) {
        return;
    }
    let gap = pf(7u);
    let here = vec2<f32>(g.xy) + 0.5;
    var d: f32;
    if (gap <= 0.0) {
        d = near_at(here);
    } else {
        let me = tone(rgb_at(g.y * w + g.x));
        var sum = 0.0;
        var t = 0.0;
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let q = clamp(here + vec2<f32>(f32(i), f32(j)) * gap, vec2<f32>(0.5), vec2<f32>(f32(w), f32(h)) - 0.5);
                let u = vec2<u32>(q);
                let c = tone(rgb_at(u.y * w + u.x)) - me;
                let k = exp(-dot(c, c) / COLOUR - 0.25 * f32(i * i + j * j));
                sum += k * near_at(q);
                t += k;
            }
        }
        d = sum / t;
    }
    let off = d - pf(8u);
    let c = min(max(abs(off) - pf(9u), 0.0) / FULL, 1.0);
    dst[g.y * w + g.x] = select(c, -c, off < 0.0);
}

// One level's cells: three vec4 each (behind, in front, filling).
// P: w, h, cells w, cells h, pixels per cell, shift x, shift y, level, boost.
@compute @workgroup_size(8, 8)
fn bokeh_cells(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    let h = pu(1u);
    let lw = pu(2u);
    let f = pu(4u);
    if (g.x >= lw || g.y >= pu(3u)) {
        return;
    }
    let sx = pu(5u);
    let sy = pu(6u);
    let k = f32(pu(7u));
    let x0 = max(g.x * f, sx) - sx;
    let y0 = max(g.y * f, sy) - sy;
    let x1 = min((g.x + 1u) * f - sx, w);
    let y1 = min((g.y + 1u) * f - sy, h);
    var s0 = vec4<f32>(0.0);
    var s1 = vec4<f32>(0.0);
    var s2 = vec4<f32>(0.0);
    var n = 0.0;
    for (var y = y0; y < y1; y++) {
        for (var x = x0; x < x1; x++) {
            let i = y * w + x;
            let c = rgb_at(i);
            let coc = b[i];
            let e = vec4<f32>(c * (1.0 + GAIN * pf(8u) * sstep(0.5, 1.0, lum2020(c))), 1.0);
            s0 += e * (LEAST + sstep((k - 1.0) / LEVELS, k / LEVELS, -coc));
            s1 += e * max(1.0 - abs(max(coc, 0.0) * LEVELS - k), 0.0);
            s2 += e * (LEAST + 1.0 - sstep(0.0, 0.25, max(coc, 0.0) * LEVELS));
            n += 1.0;
        }
    }
    let o = 12u * (g.y * lw + g.x);
    put4(o, s0 / max(n, 1.0));
    put4(o + 4u, s1 / max(n, 1.0));
    put4(o + 8u, s2 / max(n, 1.0));
}

fn put4(o: u32, v: vec4<f32>) {
    dst[o] = v.x;
    dst[o + 1u] = v.y;
    dst[o + 2u] = v.z;
    dst[o + 3u] = v.w;
}

// A level blurred with the opening's shape. a: unused, b: the opening (dx, dy, weight, 0), l1: cells.
// P: cells w, cells h, openings, radius (cells), cat's eye x0, y0, step.
@compute @workgroup_size(8, 8)
fn bokeh_disc(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    let h = pu(1u);
    if (g.x >= w || g.y >= h) {
        return;
    }
    let rho = pf(3u);
    // away from the middle the lens' barrel cuts the disc
    let cut = vec2<f32>(pf(4u), pf(5u)) + vec2<f32>(g.xy) * pf(6u);
    let cat = pf(6u) != 0.0;
    var s0 = vec4<f32>(0.0);
    var s1 = vec4<f32>(0.0);
    var s2 = vec4<f32>(0.0);
    var t = 0.0;
    for (var i = 0u; i < pu(2u); i++) {
        let d = vec2<f32>(b[4u * i], b[4u * i + 1u]);
        let q = vec2<i32>(g.xy) + vec2<i32>(d);
        if (q.x < 0 || q.y < 0 || q.x >= i32(w) || q.y >= i32(h)) {
            continue;
        }
        var k = b[4u * i + 2u];
        if (cat) {
            let u = d / rho;
            k *= 1.0 - sstep(0.95, 1.1, max(length(u - cut), length(u + cut)));
        }
        t += k;
        let o = 3u * (u32(q.y) * w + u32(q.x));
        s0 += k * l1[o];
        s1 += k * l1[o + 1u];
        s2 += k * l1[o + 2u];
    }
    let o = 12u * (g.y * w + g.x);
    t = max(t, 1e-6);
    put4(o, s0 / t);
    put4(o + 4u, s1 / t);
    put4(o + 8u, s2 / t);
}

fn cell(k: u32, i: u32) -> vec4<f32> {
    switch k {
        case 1u: { return l1[i]; }
        case 2u: { return l2[i]; }
        case 3u: { return l3[i]; }
        default: { return l4[i]; }
    }
}

// Kind `kind` of level `k` at a pixel. P from 2, for each level: cells w, h, pixels, shift x, y.
fn level_at(k: u32, kind: u32, p: vec2<u32>) -> vec4<f32> {
    let o = 5u * k - 3u;
    let size = vec2<u32>(pu(o), pu(o + 1u));
    let f = clamp((vec2<f32>(p + vec2<u32>(pu(o + 3u), pu(o + 4u))) + 0.5) / f32(pu(o + 2u)) - 0.5, vec2<f32>(0.0), vec2<f32>(size - 1u));
    let i = vec2<u32>(f);
    let j = min(i + 1u, size - 1u);
    let t = f - vec2<f32>(i);
    return mix(
        mix(cell(k, 3u * (i.y * size.x + i.x) + kind), cell(k, 3u * (i.y * size.x + j.x) + kind), t.x),
        mix(cell(k, 3u * (j.y * size.x + i.x) + kind), cell(k, 3u * (j.y * size.x + j.x) + kind), t.x),
        t.y,
    );
}

fn light(v: vec4<f32>) -> vec3<f32> {
    return v.xyz / max(v.w, 1e-9);
}

// The levels put together. P: w, h, the levels' (see `level_at`).
@compute @workgroup_size(16, 16)
fn bokeh_mix(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    if (g.x >= w || g.y >= pu(1u)) {
        return;
    }
    let i = g.y * w + g.x;
    let t = b[i] * LEVELS;
    let sharp = rgb_at(i);
    var back = sharp;
    if (t < 0.0) {
        let k = min(u32(-t), 3u);
        var from_ = sharp;
        if (k > 0u) {
            from_ = light(level_at(k, 0u, g.xy));
        }
        back = mix(from_, light(level_at(k + 1u, 0u, g.xy)), min(-t - f32(k), 1.0));
    } else if (t > 0.5) {
        back = mix(sharp, light(level_at(4u, 2u, g.xy)), sstep(0.5, 1.0, t));
    }
    var front = vec4<f32>(0.0);
    for (var k = 1u; k <= 4u; k++) {
        front += level_at(k, 1u, g.xy);
    }
    let over = max(front.w, 1.0);
    let v = back * (1.0 - front.w / over) + front.xyz / over;
    dst[3u * i] = v.x;
    dst[3u * i + 1u] = v.y;
    dst[3u * i + 2u] = v.z;
}
