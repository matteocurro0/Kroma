// Kroma: light in the air (`lightcraft_develop::Atmosphere`). Everything happens in scene-linear
// light, before the tone curve, on a small copy of the whole photo: a zoomed view, a preview and an
// export spread the same light. Bindings: a, b, c (inputs), dst.

fn rgb_a(i: u32) -> vec3<f32> {
    return vec3<f32>(a[3u * i], a[3u * i + 1u], a[3u * i + 2u]);
}

fn put_rgb(i: u32, v: vec3<f32>) {
    dst[3u * i] = v.x;
    dst[3u * i + 1u] = v.y;
    dst[3u * i + 2u] = v.z;
}

// What shines: the light of a pixel, the less the darker it is. P: count.
@compute @workgroup_size(256)
fn aria_bright(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = lin_index(g, nw);
    if (i >= pu(0u)) {
        return;
    }
    let c = max(rgb_a(i), vec3<f32>(0.0));
    let y = max(lum2020(c), 1e-6);
    // A clipped light was brighter than the photo tells.
    put_rgb(i, c * sstep(0.12, 0.8, y) * (1.0 + 2.0 * sstep(0.7, 1.0, y)));
}

// Two spreads into one: a tight one that keeps the shape of the light, a wide one for the air.
// P: count, how much of the wide one.
@compute @workgroup_size(256)
fn aria_join(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = lin_index(g, nw);
    if (i >= pu(0u)) {
        return;
    }
    let v = vec3<f32>(b[3u * i], b[3u * i + 1u], b[3u * i + 2u]);
    put_rgb(i, mix(rgb_a(i), v, pf(1u)));
}

fn at_a(p: vec2<f32>, w: u32, h: u32) -> vec3<f32> {
    let q = clamp(p, vec2<f32>(0.0), vec2<f32>(f32(w - 1u), f32(h - 1u)));
    let i = vec2<u32>(q);
    let j = min(i + vec2<u32>(1u), vec2<u32>(w - 1u, h - 1u));
    let f = q - vec2<f32>(i);
    return mix(
        mix(rgb_a(i.y * w + i.x), rgb_a(i.y * w + j.x), f.x),
        mix(rgb_a(j.y * w + i.x), rgb_a(j.y * w + j.x), f.x),
        f.y,
    );
}

fn lum_b(p: vec2<f32>, w: u32, h: u32) -> f32 {
    let q = vec2<u32>(clamp(p, vec2<f32>(0.0), vec2<f32>(f32(w - 1u), f32(h - 1u))));
    let i = 3u * (q.y * w + q.x);
    return max(lum2020(vec3<f32>(b[i], b[i + 1u], b[i + 2u])), 0.0);
}

fn beam(k: f32) -> f32 {
    return fract(sin(k * 78.233 + 1.7) * 43758.547);
}

// How strong the sun shines in a direction (turns, 0 to 1): some beams more than others.
fn beams(turn: f32, n: f32) -> f32 {
    let t = turn * n;
    let k = floor(t);
    return mix(beam(k), beam((k + 1.0) % n), smoothstep(0.0, 1.0, t - k));
}

// The light met on the way to the sun: what stands in between leaves a shadow in it. The sun
// shines of its own where the photo has none: b, the small photo, tells what is in its way.
// P: w, h, sun x, sun y (pixels), how far (long sides).
@compute @workgroup_size(16, 16)
fn aria_rays(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    let h = pu(1u);
    if (g.x >= w || g.y >= h) {
        return;
    }
    let p = vec2<f32>(g.xy);
    let sun = vec2<f32>(pf(2u), pf(3u));
    let d = sun - p;
    let len = length(d);
    let long = f32(max(w, h));
    let reach = pf(4u) * long;
    let steps = 96u;
    // From the pixel towards the sun, no farther than the light reaches.
    let run = d * min(1.0, reach / max(len, 1.0));
    // What is as bright as around the sun is sky, what is much darker stands before it.
    var sky = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let r = f32(k) * 0.7853982;
        sky = max(sky, lum_b(sun + vec2<f32>(cos(r), sin(r)) * long * 0.03, w, h));
    }
    let turn = atan2(d.y, d.x) / 6.2831853 + 0.5;
    let shine = 0.55 + 0.6 * beams(turn, 23.0) * beams(turn, 61.0) + 0.25 * beams(turn, 11.0);
    // Each pixel starts a little further on: no bands.
    let jit = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    var s = vec3<f32>(0.0);
    var tot = 0.0;
    for (var k = 0u; k < steps; k++) {
        let t = (f32(k) + jit) / f32(steps);
        let q = p + run * t;
        if (q.x < 0.0 || q.y < 0.0 || q.x > f32(w - 1u) || q.y > f32(h - 1u)) {
            s += vec3<f32>(0.13 * shine * exp(-8.0 * length(sun - q) / long));
            tot += 1.0;
            continue;
        }
        let near = 1.0 - smoothstep(0.0, 0.55, length(sun - q) / long);
        let open = smoothstep(0.2 * sky, 0.75 * sky, lum_b(q, w, h));
        s += at_a(q, w, h) * (0.15 + near) + 0.13 * shine * open * exp(-8.0 * length(sun - q) / long);
        tot += 1.0;
    }
    let fade = exp(-1.6 * len / max(reach, 1.0));
    put_rgb(g.y * w + g.x, s / tot * fade);
}

fn small(k: u32, p: vec2<f32>, w: u32, h: u32) -> vec3<f32> {
    let q = clamp(p - 0.5, vec2<f32>(0.0), vec2<f32>(f32(w - 1u), f32(h - 1u)));
    let i = vec2<u32>(q);
    let j = min(i + vec2<u32>(1u), vec2<u32>(w - 1u, h - 1u));
    let f = q - vec2<f32>(i);
    var v: array<vec3<f32>, 4>;
    let n = array<u32, 4>(i.y * w + i.x, i.y * w + j.x, j.y * w + i.x, j.y * w + j.x);
    for (var m = 0u; m < 4u; m++) {
        let o = 3u * n[m];
        if (k == 0u) {
            v[m] = vec3<f32>(b[o], b[o + 1u], b[o + 2u]);
        } else {
            v[m] = vec3<f32>(c[o], c[o + 1u], c[o + 2u]);
        }
    }
    return mix(mix(v[0], v[1], f.x), mix(v[2], v[3], f.x), f.y);
}

// Stars on the lights. a: the photo, b: the lights, seven numbers each: where (long sides), how
// strong, their colour, how far their points reach (long sides).
// P: w, h, output pixel -> long sides (6), lights, pairs of points, turn, amount, a pixel (long sides).
@compute @workgroup_size(16, 16)
fn aria_stars(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    if (g.x >= w || g.y >= pu(1u)) {
        return;
    }
    let o = vec2<f32>(g.xy) + 0.5;
    let p = vec2<f32>(pf(2u) * o.x + pf(4u) * o.y + pf(6u), pf(3u) * o.x + pf(5u) * o.y + pf(7u));
    let lines = pu(9u);
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < pu(8u); k++) {
        let e = 7u * k;
        let d = p - vec2<f32>(b[e], b[e + 1u]);
        let reach = b[e + 6u];
        let r = length(d);
        if (r >= reach) {
            continue;
        }
        var v = 0.3 * exp(-pow(r / (0.045 * reach), 2.0));
        for (var j = 0u; j < lines; j++) {
            let turn = pf(10u) + f32(j) * 3.14159265 / f32(lines);
            let u = vec2<f32>(sin(turn), -cos(turn));
            let t = abs(dot(d, u)) / reach;
            let off = abs(d.x * u.y - d.y * u.x);
            // As thin as a hair at its end, never thinner than a pixel: then it is fainter.
            let thin = reach * 0.011 * (1.0 - t) + 1e-7;
            let wide = max(thin, 0.6 * pf(12u));
            v += (thin / wide) * exp(-pow(off / wide, 2.0)) * (1.0 - t) * (1.0 - t) / (1.0 + 7.0 * t);
        }
        sum += v * b[e + 2u] * vec3<f32>(b[e + 3u], b[e + 4u], b[e + 5u]);
    }
    let i = g.y * w + g.x;
    put_rgb(i, rgb_a(i) + sum * pf(11u));
}

// The photo with it all. b: the spread light, c: the rays.
// P: w, h, small w, small h, output pixel -> normalized photo (6), glow, golden, rays, sun x, sun y.
@compute @workgroup_size(16, 16)
fn aria_lay(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = pu(0u);
    if (g.x >= w || g.y >= pu(1u)) {
        return;
    }
    let sw = pu(2u);
    let sh = pu(3u);
    let i = g.y * w + g.x;
    let o = vec2<f32>(g.xy) + 0.5;
    let uv = vec2<f32>(pf(4u) * o.x + pf(6u) * o.y + pf(8u), pf(5u) * o.x + pf(7u) * o.y + pf(9u));
    let q = uv * vec2<f32>(f32(sw), f32(sh));
    let glow = pf(10u);
    let golden = pf(11u);
    let rays = pf(12u);
    var v = rgb_a(i);
    let long = f32(max(sw, sh));
    let far = length((uv - vec2<f32>(pf(13u), pf(14u))) * vec2<f32>(f32(sw), f32(sh))) / long;
    if (golden > 0.0) {
        let y = lum2020(v);
        if (y > 0.0) {
            let t = y / (y + 0.18);
            let warm = mix(vec3<f32>(1.04, 1.0, 0.94), vec3<f32>(1.26, 0.98, 0.58), t);
            var u = v * mix(vec3<f32>(1.0), warm, golden);
            let yu = max(lum2020(u), 1e-9);
            u = u * (y / yu);
            u = vec3<f32>(y) + (u - vec3<f32>(y)) * (1.0 + 0.14 * golden);
            // The low sun lights the bright side and leaves the shadows to the sky.
            v = max(u, vec3<f32>(0.0)) * (1.0 + golden * 0.22 * (t - 0.35));
        }
        v += vec3<f32>(1.0, 0.56, 0.2) * golden * 0.05 * exp(-2.6 * far);
    }
    if (glow > 0.0) {
        let s = small(0u, q, sw, sh);
        let tint = mix(vec3<f32>(1.0), vec3<f32>(1.08, 0.98, 0.82), golden);
        // Light that spreads leaves where it was, and more of it is seen in the dark.
        let y = lum2020(s);
        let more = max(y - lum2020(v), 0.0) / max(y, 1e-6);
        v = v * (1.0 - 0.1 * glow) + s * tint * glow * mix(0.3, 2.0, more);
    }
    if (rays > 0.0) {
        v += small(1u, q, sw, sh) * mix(vec3<f32>(1.1, 0.98, 0.78), vec3<f32>(1.2, 0.84, 0.46), golden) * 6.0 * rays;
        // The sun itself, small and soft.
        v += vec3<f32>(1.0, 0.93, 0.78) * rays * (2.2 * exp(-pow(far / 0.012, 2.0)) + 0.35 * exp(-far / 0.022));
    }
    put_rgb(i, v);
}
