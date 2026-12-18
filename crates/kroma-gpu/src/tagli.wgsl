// Clipping warning: highlights clipped in any channel turn red, shadows black in every
// channel turn blue; everything else stays transparent. Reads the developed preview
// (8-bit, display encoded) and writes an overlay of the same size.

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let d = textureDimensions(src);
    if (id.x >= d.x || id.y >= d.y) {
        return;
    }
    let c = textureLoad(src, vec2<i32>(id.xy), 0).rgb;
    var o = vec4<f32>(0.0);
    if (max(c.r, max(c.g, c.b)) >= 254.5 / 255.0) {
        o = vec4<f32>(1.0, 0.16, 0.1, 1.0);
    } else if (max(c.r, max(c.g, c.b)) <= 0.5 / 255.0) {
        o = vec4<f32>(0.2, 0.45, 1.0, 1.0);
    }
    textureStore(dst, vec2<i32>(id.xy), o);
}
