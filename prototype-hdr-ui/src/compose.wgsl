// Final pass: HDR photo (linear, 1.0 = SDR white) under the Slint UI (sRGB 8-bit,
// premultiplied), encoded for the surface's colour space.

struct U {
    mode: u32,        // 0 sRGB encode, 1 scRGB linear, 3 PQ, 5 sRGB hardware-encoded
    ref_nits: f32,    // SDR white luminance, for PQ
    exposure: f32,    // EV applied to the photo
    headroom: f32,    // brightest photo value shown, in multiples of SDR white (1 in SDR)
    width: f32,
    height: f32,
    photo_w: f32,
    photo_h: f32,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var photo: texture_2d<f32>;
@group(0) @binding(2) var photo_sampler: sampler;
@group(0) @binding(3) var ui: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn srgb_decode(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn pq_encode(nits: vec3<f32>) -> vec3<f32> {
    let y = clamp(nits / 10000.0, vec3<f32>(0.0), vec3<f32>(1.0));
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let ym = pow(y, vec3<f32>(m1));
    return pow((c1 + c2 * ym) / (1.0 + c3 * ym), vec3<f32>(m2));
}

// Rec.709 → Rec.2020 primaries (both linear, D65), for PQ which expects BT.2020.
fn rec709_to_2020(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(c, vec3<f32>(0.6274, 0.3293, 0.0433)),
        dot(c, vec3<f32>(0.0691, 0.9195, 0.0114)),
        dot(c, vec3<f32>(0.0164, 0.0880, 0.8956)),
    );
}

// Keeps values up to SDR white unchanged and rolls highlights off towards `h`.
fn shoulder(v: vec3<f32>, h: f32) -> vec3<f32> {
    if (h <= 1.0) {
        return min(v, vec3<f32>(1.0));
    }
    let over = max(v - 1.0, vec3<f32>(0.0));
    let rolled = 1.0 + (h - 1.0) * (1.0 - exp(-over / (h - 1.0)));
    return select(rolled, v, v <= vec3<f32>(1.0));
}

fn photo_at(pos: vec2<f32>) -> vec3<f32> {
    // "Contain" fit of the photo into the window.
    let scale = min(u.width / u.photo_w, u.height / u.photo_h);
    let size = vec2<f32>(u.photo_w, u.photo_h) * scale;
    let origin = (vec2<f32>(u.width, u.height) - size) * 0.5;
    let uv = (pos - origin) / size;
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec3<f32>(0.01);
    }
    let lin = textureSampleLevel(photo, photo_sampler, uv, 0.0).rgb * exp2(u.exposure);
    return shoulder(max(lin, vec3<f32>(0.0)), u.headroom);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var c = photo_at(pos.xy);
    let ui_px = textureLoad(ui, vec2<i32>(pos.xy), 0);
    if (ui_px.a > 0.0) {
        let straight = ui_px.rgb / max(ui_px.a, 1e-4);
        c = srgb_decode(clamp(straight, vec3<f32>(0.0), vec3<f32>(1.0))) * ui_px.a + c * (1.0 - ui_px.a);
    }
    var e: vec3<f32>;
    switch u.mode {
        case 1u: { e = c; }
        case 3u: { e = pq_encode(rec709_to_2020(c) * u.ref_nits); }
        case 5u: { e = min(c, vec3<f32>(1.0)); }
        default: { e = srgb_encode(min(c, vec3<f32>(1.0))); }
    }
    return vec4<f32>(e, 1.0);
}
