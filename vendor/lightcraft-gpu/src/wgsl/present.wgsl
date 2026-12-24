// Handing a finished render to the window without a readback (`render::present`).
// Bindings: px (packed RGBA8 output), dst (packed RGBA8, padded rows), count (one atomic word).

// Pixels whose alpha is not 255: work that never ran (the readback's `unwritten`). P[0] = pixels.
@compute @workgroup_size(256)
fn unwritten(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = lin_index(g, nw);
    if (i >= pu(0u)) {
        return;
    }
    if ((px[i] >> 24u) != 255u) {
        atomicAdd(&count[0], 1u);
    }
}

// Rows of P[0] pixels (P[1] rows) re-laid at a stride of P[2] pixels (texture copies take rows of a
// multiple of 256 bytes).
@compute @workgroup_size(16, 16)
fn pad_rows(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= pu(0u) || g.y >= pu(1u)) {
        return;
    }
    dst[g.y * pu(2u) + g.x] = px[g.y * pu(0u) + g.x];
}

// Kroma: a float render (`px`: three words per pixel, each a linear value with DEEP_WRITTEN set)
// handed to an HDR window. P[0] x P[1] pixels, written at a stride of P[2] pixels.

fn deep_at(i: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3<u32>(px[i], px[i + 1u], px[i + 2u]) & vec3<u32>(~DEEP_WRITTEN));
}

// As packed 8-bit sRGB, values above white clipped. Alpha 255 only where the pixel was written.
@compute @workgroup_size(16, 16)
fn deep_srgb8(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= pu(0u) || g.y >= pu(1u)) {
        return;
    }
    let i = (g.y * pu(0u) + g.x) * 3u;
    if ((px[i] & px[i + 1u] & px[i + 2u] & DEEP_WRITTEN) == 0u) {
        return;
    }
    let v = clamp(deep_at(i), vec3<f32>(0.0), vec3<f32>(1.0));
    let e = select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308));
    dst[g.y * pu(2u) + g.x] = pack4x8unorm(vec4<f32>(e, 1.0));
}

// As half floats, two words per pixel.
@compute @workgroup_size(16, 16)
fn deep_f16(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= pu(0u) || g.y >= pu(1u)) {
        return;
    }
    let v = deep_at((g.y * pu(0u) + g.x) * 3u);
    let o = (g.y * pu(2u) + g.x) * 2u;
    dst[o] = pack2x16float(v.rg);
    dst[o + 1u] = pack2x16float(vec2<f32>(v.b, 1.0));
}

// One mask's alpha (`px`: floats, from word P[3]) as a colour to lay over the photo: P[4] the
// colour (packed RGB), P[5] its opacity.
@compute @workgroup_size(16, 16)
fn veil(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= pu(0u) || g.y >= pu(1u)) {
        return;
    }
    let a = clamp(bitcast<f32>(px[pu(3u) + g.y * pu(0u) + g.x]) * pf(5u), 0.0, 1.0);
    dst[g.y * pu(2u) + g.x] = (pu(4u) & 0xffffffu) | (u32(a * 255.0 + 0.5) << 24u);
}
