// HDR probe: draws neutral patches at multiples of SDR reference white and encodes them
// for the surface's colour space. Value 1.0 = SDR reference white (the UI's white).

struct U {
    mode: u32,          // 0 sRGB (encode, clamp), 1 linear extended (scRGB), 2 extended sRGB,
                        // 3 PQ (HDR10), 4 HLG, 5 sRGB with hardware encode (write linear)
    ref_nits: f32,      // luminance of SDR white, for PQ / HLG
    width: f32,
    height: f32,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var text: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

const PATCHES: array<f32, 6> = array<f32, 6>(0.5, 1.0, 2.0, 4.0, 8.0, 16.0);

fn scene(uv: vec2<f32>) -> f32 {
    // Patch row: must match PATCH_* in lib.rs.
    if (uv.y > 0.58 && uv.y < 0.76 && uv.x > 0.05 && uv.x < 0.95) {
        let t = (uv.x - 0.05) / 0.90 * 6.0;
        let i = u32(floor(t));
        let f = fract(t);
        if (f > 0.08 && f < 0.92 && i < 6u) {
            return PATCHES[i];
        }
    }
    // Ramp: 1/16x to 16x of SDR white, log spaced.
    if (uv.y > 0.86 && uv.y < 0.95 && uv.x > 0.05 && uv.x < 0.95) {
        let t = (uv.x - 0.05) / 0.90;
        return exp2(-4.0 + 8.0 * t);
    }
    return 0.03;
}

fn srgb_oetf(x: f32) -> f32 {
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn pq_oetf(nits: f32) -> f32 {
    let y = clamp(nits / 10000.0, 0.0, 1.0);
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let ym = pow(y, m1);
    return pow((c1 + c2 * ym) / (1.0 + c3 * ym), m2);
}

fn hlg_oetf(e: f32) -> f32 {
    let x = clamp(e, 0.0, 1.0);
    if (x <= 1.0 / 12.0) {
        return sqrt(3.0 * x);
    }
    return 0.17883277 * log(12.0 * x - 0.28466892) + 0.55991073;
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / vec2<f32>(u.width, u.height);
    var v = scene(uv);
    let t = textureLoad(text, vec2<i32>(pos.xy), 0).r;
    if (t > 0.5) {
        v = 1.0;
    }
    var e: f32;
    switch u.mode {
        case 1u: { e = v; }
        case 2u: { e = srgb_oetf(v); }
        case 3u: { e = pq_oetf(v * u.ref_nits); }
        // HLG nominal peak 1000 nits; approximate, ignores the OOTF.
        case 4u: { e = hlg_oetf(v * u.ref_nits / 1000.0); }
        case 5u: { e = min(v, 1.0); }
        default: { e = srgb_oetf(min(v, 1.0)); }
    }
    return vec4<f32>(e, e, e, 1.0);
}
