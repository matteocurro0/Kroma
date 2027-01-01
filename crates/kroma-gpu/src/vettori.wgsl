// The vectorscope: every sampled pixel of the developed preview falls at its hue (the angle) and
// its saturation (how far from the middle), on the Cb/Cr plane of BT.709. Red is up, blue right.

struct P {
    passo: u32,
    scala: f32,
    chiaro: f32,
    lato: u32,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> conti: array<atomic<u32>>;
@group(0) @binding(2) var<uniform> p: P;
@group(0) @binding(3) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(16, 16)
fn conta(@builtin(global_invocation_id) id: vec3<u32>) {
    let q = id.xy * p.passo;
    let d = textureDimensions(src);
    if (q.x >= d.x || q.y >= d.y) {
        return;
    }
    let c = textureLoad(src, vec2<i32>(q), 0).rgb;
    let y = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    var v = vec2<f32>((c.b - y) / 1.8556, (c.r - y) / 1.5748) * p.scala;
    // Looked at from near, the most vivid ones stay on the rim.
    if (p.scala > 1.0) {
        v *= min(1.0, 0.488 / max(length(v), 1e-4));
    }
    let n = f32(p.lato);
    // Shared between the cells it falls among, in sixteenths: 8-bit codes leave no lattice.
    let w = clamp((vec2<f32>(v.x, -v.y) + 0.5) * n - 0.5, vec2<f32>(0.0), vec2<f32>(n - 1.001));
    let i = vec2<u32>(w);
    let f = w - vec2<f32>(i);
    for (var k = 0u; k < 4u; k++) {
        let o = vec2<u32>(k & 1u, k >> 1u);
        let g = select(vec2<f32>(1.0) - f, f, o == vec2<u32>(1u));
        let j = min(i + o, vec2<u32>(p.lato - 1u));
        atomicAdd(&conti[j.y * p.lato + j.x], u32(round(16.0 * g.x * g.y)));
    }
}

fn cella(q: vec2<i32>) -> f32 {
    let m = i32(p.lato) - 1;
    let j = clamp(q, vec2<i32>(0), vec2<i32>(m));
    return f32(atomicLoad(&conti[u32(j.y * (m + 1) + j.x)]));
}

@compute @workgroup_size(16, 16)
fn disegna(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.lato || id.y >= p.lato) {
        return;
    }
    let q = vec2<i32>(id.xy);
    var n = 0.0;
    for (var a = -1; a <= 1; a++) {
        for (var b = -1; b <= 1; b++) {
            n += cella(q + vec2<i32>(a, b)) * f32((2 - abs(a)) * (2 - abs(b))) / 16.0;
        }
    }
    // Share of the whole, on a logarithmic scale: a few pixels of a colour already show.
    let d = textureDimensions(src) / p.passo;
    let parte = n / 16.0 / f32(max(d.x * d.y, 1u)) * f32(p.lato * p.lato);
    let t = clamp(log2(1.0 + 6.0 * parte) / 7.0, 0.0, 1.0);
    // The colour that stands there.
    let v = (vec2<f32>(id.xy) + 0.5) / f32(p.lato) - 0.5;
    let cb = v.x / p.scala;
    let cr = -v.y / p.scala;
    var c = vec3<f32>(1.5748 * cr, -0.1873 * cb - 0.4681 * cr, 1.8556 * cb);
    let forte = max(max(abs(c.r), abs(c.g)), max(abs(c.b), 0.02));
    c = select(vec3<f32>(0.72), vec3<f32>(0.42), p.chiaro > 0.5) + 0.42 * c / forte * smoothstep(0.0, 0.06, length(v));
    let a = smoothstep(0.0, 0.22, t) * mix(0.35, 1.0, t);
    textureStore(dst, q, vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a));
}
