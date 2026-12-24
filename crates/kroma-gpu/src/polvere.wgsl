// Dust view: what stands out from its blurred surroundings, white on black, so that a sensor's
// faint specks show on an even sky. Reads the developed preview (8-bit, display encoded).
//
// The surroundings are blurred on a small copy: `riduci` averages the luminance over blocks,
// `sfoca` runs along one axis, `mostra` compares the photo with the blur.

struct Dati {
    // Side of a block, blur sigma in blocks, threshold, 1 when `sfoca` runs down.
    lato: u32,
    sigma: f32,
    soglia: f32,
    giu: u32,
}

@group(0) @binding(0) var foto: texture_2d<f32>;
@group(0) @binding(1) var piccola: texture_2d<f32>;
@group(0) @binding(2) var uscita: texture_storage_2d<r32float, write>;
@group(0) @binding(3) var velo: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var<uniform> d: Dati;

fn luce(p: vec2<i32>) -> f32 {
    let m = vec2<i32>(textureDimensions(foto)) - 1;
    return dot(textureLoad(foto, clamp(p, vec2<i32>(0), m), 0).rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
}

@compute @workgroup_size(16, 16)
fn riduci(@builtin(global_invocation_id) id: vec3<u32>) {
    let g = textureDimensions(uscita);
    if (id.x >= g.x || id.y >= g.y) {
        return;
    }
    let t = textureDimensions(foto);
    let da = id.xy * d.lato;
    let a = min(da + d.lato, t);
    var s = 0.0;
    for (var y = da.y; y < a.y; y++) {
        for (var x = da.x; x < a.x; x++) {
            s += luce(vec2<i32>(vec2<u32>(x, y)));
        }
    }
    let n = max((a.x - da.x) * (a.y - da.y), 1u);
    textureStore(uscita, vec2<i32>(id.xy), vec4<f32>(s / f32(n), 0.0, 0.0, 1.0));
}

@compute @workgroup_size(16, 16)
fn sfoca(@builtin(global_invocation_id) id: vec3<u32>) {
    let g = textureDimensions(uscita);
    if (id.x >= g.x || id.y >= g.y) {
        return;
    }
    let passo = select(vec2<i32>(1, 0), vec2<i32>(0, 1), d.giu == 1u);
    let m = vec2<i32>(g) - 1;
    let r = i32(ceil(3.0 * d.sigma));
    var s = 0.0;
    var w = 0.0;
    for (var k = -r; k <= r; k++) {
        let q = f32(k) / d.sigma;
        let p = exp(-0.5 * q * q);
        s += p * textureLoad(piccola, clamp(vec2<i32>(id.xy) + k * passo, vec2<i32>(0), m), 0).r;
        w += p;
    }
    textureStore(uscita, vec2<i32>(id.xy), vec4<f32>(s / w, 0.0, 0.0, 1.0));
}

@compute @workgroup_size(16, 16)
fn mostra(@builtin(global_invocation_id) id: vec3<u32>) {
    let g = textureDimensions(velo);
    if (id.x >= g.x || id.y >= g.y) {
        return;
    }
    let p = vec2<i32>(id.xy);
    // A pixel alone is noise: a small cross around it.
    let l = (2.0 * luce(p) + luce(p + vec2<i32>(1, 0)) + luce(p - vec2<i32>(1, 0))
        + luce(p + vec2<i32>(0, 1)) + luce(p - vec2<i32>(0, 1))) / 6.0;
    let q = (vec2<f32>(id.xy) + 0.5) / f32(d.lato) - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let m = vec2<i32>(textureDimensions(piccola)) - 1;
    let z = vec2<i32>(0);
    let a = textureLoad(piccola, clamp(i, z, m), 0).r;
    let b = textureLoad(piccola, clamp(i + vec2<i32>(1, 0), z, m), 0).r;
    let c = textureLoad(piccola, clamp(i + vec2<i32>(0, 1), z, m), 0).r;
    let e = textureLoad(piccola, clamp(i + vec2<i32>(1, 1), z, m), 0).r;
    let intorno = mix(mix(a, b, f.x), mix(c, e, f.x), f.y);
    let v = smoothstep(0.6 * d.soglia, 1.6 * d.soglia, abs(l - intorno));
    textureStore(velo, p, vec4<f32>(vec3<f32>(v), 1.0));
}
