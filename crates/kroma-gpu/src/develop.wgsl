// Kroma prototype develop kernel.
//
// Input: scene-referred linear Rec.709 RGB (rgba16float), as a demosaiced RAW would give.
// Output: display-referred sRGB-encoded RGBA8, sampled directly by the Slint UI.
// One invocation per output pixel; no CPU round trip.

struct Params {
    exposure_ev: f32,
    temperature: f32, // -1 cool .. +1 warm
    tint: f32,        // -1 green .. +1 magenta
    contrast: f32,    // -1 .. +1
    highlights: f32,  // -1 recover .. +1 boost
    shadows: f32,     // -1 crush .. +1 lift
    saturation: f32,  // -1 grey .. +1 double
    _pad: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> p: Params;

const MID_GREY: f32 = 0.18;
const REC709_Y: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, REC709_Y);
}

// Simple white balance: scale R/B against each other for temperature,
// G against R+B for tint, then renormalise so mid grey keeps its luminance.
fn white_balance(c: vec3<f32>) -> vec3<f32> {
    let t = p.temperature * 0.35;
    let g = p.tint * 0.25;
    var m = vec3<f32>(exp2(t), exp2(-g), exp2(-t));
    m = m / luminance(m);
    return c * m;
}

// Tone adjustments in log2 space around mid grey (stops).
fn tone(c_in: vec3<f32>) -> vec3<f32> {
    var c = c_in;
    let y = log2(max(luminance(c), 1e-6) / MID_GREY);

    let shadow_w = 1.0 - smoothstep(-7.0, 0.0, y);
    let high_w = smoothstep(-0.5, 4.0, y);
    var stops = p.shadows * shadow_w * 2.0 + p.highlights * high_w * 2.0;

    // Contrast pivots on mid grey; clamp so deep shadows don't explode.
    stops += clamp(y, -8.0, 8.0) * p.contrast * 0.6;

    c = c * exp2(stops);
    return c;
}

fn saturate_color(c: vec3<f32>) -> vec3<f32> {
    let l = luminance(c);
    return max(mix(vec3<f32>(l), c, 1.0 + p.saturation), vec3<f32>(0.0));
}

// Filmic shoulder (Narkowicz ACES fit), applied per channel.
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let cc = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (cc * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn srgb_oetf(x: vec3<f32>) -> vec3<f32> {
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, x <= vec3<f32>(0.0031308));
}

@compute @workgroup_size(16, 16, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(dst);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    var c = textureLoad(src, vec2<i32>(gid.xy), 0).rgb;
    c = white_balance(c);
    c = c * exp2(p.exposure_ev);
    c = tone(c);
    c = saturate_color(c);
    c = tonemap(c * 0.8);
    textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(srgb_oetf(c), 1.0));
}
