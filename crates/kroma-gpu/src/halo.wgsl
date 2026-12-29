// The halo around the photo, computed from the developed preview once per edit.
//
//   reduce:   preview (display-encoded RGBA8) -> small linear image (box average)
//   blur_h/v: separable Gaussian on the small image          (mode "alone sfocato")
//   dominant: 4x3 zone averages, smoothly blended             (mode "colori dominanti")
//   finish:   brightness + saturation (or a tint of white, in the light theme), back to display encoding; while another photo comes in,
//             mixed with the halo of the one before
//
// The UI stretches the small result to the whole window; bilinear filtering of an
// already blurred image keeps it smooth.

struct Params {
    brightness: f32,
    saturation: f32,
    // How much of the halo before is still there, 1 to 0.
    before: f32,
    // Around a light interface: how much of the photo's colour is left in the white. 0 is dark.
    light: f32,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> p: Params;
@group(0) @binding(4) var previous: texture_2d<f32>;
@group(0) @binding(3) var out8: texture_storage_2d<rgba8unorm, write>;

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3(0.0)), vec3(2.2));
}

fn to_display(c: vec3<f32>) -> vec3<f32> {
    return pow(clamp(c, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2));
}

@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    let out_size = textureDimensions(dst);
    if (id.x >= out_size.x || id.y >= out_size.y) {
        return;
    }
    let in_size = textureDimensions(src);
    let x0 = id.x * in_size.x / out_size.x;
    let x1 = max(x0 + 1u, (id.x + 1u) * in_size.x / out_size.x);
    let y0 = id.y * in_size.y / out_size.y;
    let y1 = max(y0 + 1u, (id.y + 1u) * in_size.y / out_size.y);
    // Sample a sparse grid of the block: at most 16x16 reads per output pixel.
    let sx = max(1u, (x1 - x0) / 16u);
    let sy = max(1u, (y1 - y0) / 16u);
    var sum = vec3(0.0);
    var n = 0.0;
    for (var y = y0; y < y1; y += sy) {
        for (var x = x0; x < x1; x += sx) {
            sum += to_linear(textureLoad(src, vec2(x, y), 0).rgb);
            n += 1.0;
        }
    }
    textureStore(dst, vec2(id.x, id.y), vec4(sum / n, 1.0));
}

const RADIUS: i32 = 14;
const SIGMA: f32 = 6.0;

fn blur(id: vec2<u32>, dir: vec2<i32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let c = vec2<i32>(id);
    if (c.x >= size.x || c.y >= size.y) {
        return;
    }
    var sum = vec3(0.0);
    var wsum = 0.0;
    for (var i = -RADIUS; i <= RADIUS; i++) {
        let q = clamp(c + dir * i, vec2(0), size - vec2(1));
        let w = exp(-f32(i * i) / (2.0 * SIGMA * SIGMA));
        sum += textureLoad(src, q, 0).rgb * w;
        wsum += w;
    }
    textureStore(dst, c, vec4(sum / wsum, 1.0));
}

@compute @workgroup_size(8, 8)
fn blur_h(@builtin(global_invocation_id) id: vec3<u32>) {
    blur(id.xy, vec2(1, 0));
}

@compute @workgroup_size(8, 8)
fn blur_v(@builtin(global_invocation_id) id: vec3<u32>) {
    blur(id.xy, vec2(0, 1));
}

const ZONES: vec2<i32> = vec2(4, 3);

// Average colour of zone (zx, zy) of the small image.
fn zone(zx: i32, zy: i32) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(src));
    let z = clamp(vec2(zx, zy), vec2(0), ZONES - vec2(1));
    let a = z * size / ZONES;
    let b = (z + vec2(1)) * size / ZONES;
    var sum = vec3(0.0);
    var n = 0.0;
    for (var y = a.y; y < b.y; y++) {
        for (var x = a.x; x < b.x; x++) {
            sum += textureLoad(src, vec2(x, y), 0).rgb;
            n += 1.0;
        }
    }
    return sum / max(n, 1.0);
}

@compute @workgroup_size(8, 8)
fn dominant(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) {
        return;
    }
    // Position in zone units, centred on zone centres, eased so zones read as patches.
    let pos = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size) * vec2<f32>(ZONES) - 0.5;
    let base = vec2<i32>(floor(pos));
    let f = smoothstep(vec2(0.0), vec2(1.0), fract(pos));
    let c00 = zone(base.x, base.y);
    let c10 = zone(base.x + 1, base.y);
    let c01 = zone(base.x, base.y + 1);
    let c11 = zone(base.x + 1, base.y + 1);
    let c = mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    textureStore(dst, vec2(id.x, id.y), vec4(c, 1.0));
}

/// The halo before at `uv`, whatever its size.
fn halo_before(uv: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(previous)) - 1;
    let pos = uv * vec2<f32>(last + 1) - 0.5;
    let a = clamp(vec2<i32>(floor(pos)), vec2(0), last);
    let b = min(a + 1, last);
    let f = clamp(pos - vec2<f32>(a), vec2(0.0), vec2(1.0));
    let top = mix(textureLoad(previous, a, 0).rgb, textureLoad(previous, vec2(b.x, a.y), 0).rgb, f.x);
    let low = mix(textureLoad(previous, vec2(a.x, b.y), 0).rgb, textureLoad(previous, b, 0).rgb, f.x);
    return mix(top, low, f.y);
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out8);
    if (id.x >= size.x || id.y >= size.y) {
        return;
    }
    let c = textureLoad(src, vec2(id.x, id.y), 0).rgb;
    let luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    let saturated = max(vec3(0.0), mix(vec3(luma), c, p.saturation));
    var now = to_display(saturated * p.brightness);
    if (p.light > 0.0) {
        now = mix(vec3(0.94), to_display(saturated), p.light);
    }
    let before = halo_before((vec2<f32>(id.xy) + 0.5) / vec2<f32>(size));
    textureStore(out8, vec2(id.x, id.y), vec4(mix(now, before, p.before), 1.0));
}
