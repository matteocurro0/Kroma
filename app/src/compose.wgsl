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
    // How many pixels one of the blurred background's stands for.
    sfoca: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var photo: texture_2d<f32>;
@group(0) @binding(2) var lin_sampler: sampler;
@group(0) @binding(3) var ui: texture_2d<f32>;
@group(0) @binding(4) var halo: texture_2d<f32>;

@group(0) @binding(5) var sharp: texture_2d<f32>;
// The background and the photo, small and blurred, in sRGB: what menus let through.
@group(0) @binding(6) var velata: texture_2d<f32>;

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

// What is under the interface at a point of the window, linear.
fn sotto(pos: vec2<f32>) -> vec3<f32> {
    let uv_win = pos / vec2<f32>(u.width, u.height);
    // Background: the halo stretched over the window, or neutral grey.
    var c = u.neutro.rgb;
    if (u.sfondo == 0u) {
        c = srgb_decode(textureSampleLevel(halo, lin_sampler, uv_win, 0.0).rgb);
    }
    // The photo in its rectangle.
    if (u.rw > 0.0) {
        let q = pos - vec2<f32>(u.rx, u.ry);
        if (all(q >= vec2<f32>(0.0)) && all(q <= vec2<f32>(u.rw, u.rh))) {
            let n = (pos - u.nitida.xy) / max(u.nitida.zw, vec2<f32>(1.0));
            var p: vec3<f32>;
            var srgb = u.photo_srgb;
            if (u.nitida.z > 0.0 && all(n >= vec2<f32>(0.0)) && all(n <= vec2<f32>(1.0))) {
                p = textureSampleLevel(sharp, lin_sampler, n, 0.0).rgb;
                srgb = u.nitida_srgb;
            } else {
                let uv = (pos - u.intera.xy) / max(u.intera.zw, vec2<f32>(1.0));
                p = textureSampleLevel(photo, lin_sampler, uv, 0.0).rgb;
            }
            if (srgb == 1u) {
                c = srgb_decode(p);
            } else {
                c = shoulder(max(p, vec3<f32>(0.0)), u.headroom);
            }
        }
    }
    return c;
}

// The background, `sfoca.x` times smaller: each pixel the mean of a few of
// those it stands for (the blur hides the rest).
@fragment
fn fs_piccola(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var s = vec3<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let d = (vec2<f32>(f32(i % 2u), f32(i / 2u)) - 0.5) / 2.0;
        // Above white it would only glare through.
        s += srgb_encode(min(sotto((pos.xy + d) * u.sfoca.x), vec3<f32>(1.0)));
    }
    return vec4<f32>(s / 4.0, 1.0);
}

fn sfocata(pos: vec2<f32>, verso: vec2<f32>) -> vec4<f32> {
    let dim = vec2<f32>(textureDimensions(velata));
    var s = textureSampleLevel(velata, lin_sampler, pos / dim, 0.0).rgb;
    var n = 1.0;
    // Two pixels at a time, between them.
    for (var i = 1; i <= 7; i++) {
        let d = f32(i) * 2.0 - 0.5;
        let p = exp(-d * d / 50.0);
        s += p * textureSampleLevel(velata, lin_sampler, (pos + verso * d) / dim, 0.0).rgb;
        s += p * textureSampleLevel(velata, lin_sampler, (pos - verso * d) / dim, 0.0).rgb;
        n += 2.0 * p;
    }
    return vec4<f32>(s / n, 1.0);
}

@fragment
fn fs_orizzontale(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return sfocata(pos.xy, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_verticale(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return sfocata(pos.xy, vec2<f32>(0.0, 1.0));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var c = sotto(pos.xy);
    // The UI over everything.
    // (the second window has none)
    var ui_px = vec4<f32>(0.0);
    if (all(vec2<u32>(pos.xy) < textureDimensions(ui))) {
        ui_px = textureLoad(ui, vec2<i32>(pos.xy), 0);
    }
    if (ui_px.a > 0.0) {
        let straight = clamp(ui_px.rgb / max(ui_px.a, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
        // Mixed in sRGB, as the normal window does: in linear light what is see-through looks paler.
        var sfondo = srgb_encode(c);
        // Menus are nearly opaque: what they let through is blurred, and never brighter than white.
        let menu = smoothstep(0.72, 0.755, ui_px.a);
        if (menu > 0.0) {
            let dim = vec2<f32>(textureDimensions(velata)) * u.sfoca.x;
            let v = textureSampleLevel(velata, lin_sampler, pos.xy / dim, 0.0).rgb;
            sfondo = mix(sfondo, v, menu);
        }
        c = srgb_decode(straight * ui_px.a + sfondo * (1.0 - ui_px.a));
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
