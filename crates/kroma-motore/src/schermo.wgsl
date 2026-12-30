// From the colours of the screen to its signals: three curves, or a cube when the profile has one.

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;
// The cube's side (0: curves), then its colours, red fastest.
@group(0) @binding(2) var<storage, read> tavola: array<u32>;

fn voce(i: u32) -> vec3<f32> {
    return unpack4x8unorm(tavola[i + 1u]).rgb;
}

fn cubo(n: u32, c: vec3<f32>) -> vec3<f32> {
    let p = c * f32(n - 1u);
    let a = vec3<u32>(min(p, vec3<f32>(f32(n - 2u))));
    let f = p - vec3<f32>(a);
    var o = vec3<f32>(0.0);
    for (var k = 0u; k < 8u; k++) {
        let d = vec3<u32>(k & 1u, (k >> 1u) & 1u, k >> 2u);
        let q = a + d;
        let w = mix(vec3<f32>(1.0) - f, f, vec3<f32>(d));
        o += voce(q.x + n * (q.y + n * q.z)) * w.x * w.y * w.z;
    }
    return o;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let d = textureDimensions(src);
    if (id.x >= d.x || id.y >= d.y) {
        return;
    }
    let c = textureLoad(src, vec2<i32>(id.xy), 0);
    var o: vec3<f32>;
    if (tavola[0] == 0u) {
        let i = vec3<u32>(round(c.rgb * 255.0));
        o = vec3<f32>(voce(i.r).r, voce(i.g).g, voce(i.b).b);
    } else {
        o = cubo(tavola[0], c.rgb);
    }
    textureStore(dst, vec2<i32>(id.xy), vec4<f32>(o, c.a));
}
