// The HDR window's final pass: the halo (or the neutral grey), the photo in its rectangle
// (linear Rec.709 HDR with 1.0 = SDR white, or 8-bit sRGB), and the Slint UI over both (8-bit sRGB,
// premultiplied), encoded for the surface's colour space.

struct U {
    mode: u32,        // 0 sRGB encode, 1 scRGB linear, 3 PQ, 5 sRGB hardware-encoded
    ref_nits: f32,    // SDR white luminance, for PQ
    headroom: f32,    // brightest photo value shown, in multiples of SDR white (1 in SDR)
    photo_srgb: u32,  // 1: the photo texture is 8-bit sRGB-encoded; 0: linear float
    width: f32,
    height: f32,
    // The part of the window the photo may cover (w = 0: no photo).
    rx: f32,
    ry: f32,
    rw: f32,
    rh: f32,
    // 0 halo texture, 1 neutral colour.
    sfondo: u32,
    // 1: the sharp picture is 8-bit sRGB-encoded.
    nitida_srgb: u32,
    // Where the whole photo lies, and its sharp part (z = 0: none): x, y, width, height.
    intera: vec4<f32>,
    nitida: vec4<f32>,
    neutro: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var photo: texture_2d<f32>;
@group(0) @binding(2) var lin_sampler: sampler;
@group(0) @binding(3) var ui: texture_2d<f32>;
@group(0) @binding(4) var halo: texture_2d<f32>;

@group(0) @binding(5) var sharp: texture_2d<f32>;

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

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv_win = pos.xy / vec2<f32>(u.width, u.height);
    // Background: the halo stretched over the window, or neutral grey.
    var c = u.neutro.rgb;
    if (u.sfondo == 0u) {
        c = srgb_decode(textureSampleLevel(halo, lin_sampler, uv_win, 0.0).rgb);
    }
    // The photo in its rectangle.
    if (u.rw > 0.0) {
        let q = pos.xy - vec2<f32>(u.rx, u.ry);
        if (all(q >= vec2<f32>(0.0)) && all(q <= vec2<f32>(u.rw, u.rh))) {
            let n = (pos.xy - u.nitida.xy) / max(u.nitida.zw, vec2<f32>(1.0));
            var p: vec3<f32>;
            var srgb = u.photo_srgb;
            if (u.nitida.z > 0.0 && all(n >= vec2<f32>(0.0)) && all(n <= vec2<f32>(1.0))) {
                p = textureSampleLevel(sharp, lin_sampler, n, 0.0).rgb;
                srgb = u.nitida_srgb;
            } else {
                let uv = (pos.xy - u.intera.xy) / max(u.intera.zw, vec2<f32>(1.0));
                p = textureSampleLevel(photo, lin_sampler, uv, 0.0).rgb;
            }
            if (srgb == 1u) {
                c = srgb_decode(p);
            } else {
                c = shoulder(max(p, vec3<f32>(0.0)), u.headroom);
            }
        }
    }
    // The UI over everything.
    // (the second window has none)
    var ui_px = vec4<f32>(0.0);
    if (all(vec2<u32>(pos.xy) < textureDimensions(ui))) {
        ui_px = textureLoad(ui, vec2<i32>(pos.xy), 0);
    }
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
