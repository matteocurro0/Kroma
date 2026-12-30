// The one layer Kroma's networks are made of (`rete.rs`): a convolution as a matrix product, after
// LightCraft's `nn_conv.wgsl`. Every output pixel is a row of A, every input channel of every tap
// of the kernel a column of A and a row of W, every output channel a column of W. A workgroup makes
// a BM x BN block of the product and walks the K columns BK at a time through workgroup memory.
//
// Tensors keep their channels innermost, in fours. Two tensors can be added on the way in (`piu`)
// or one to the result on the way out (`somma`), and every channel has its own slope below zero.
//
// `modo`: 0 the same size; 1 a 2 x 2 kernel every two pixels, half the size; 2 its transpose, twice
// the size (the columns are dy, dx, channel, and land in the output's pixel 2y + dy, 2x + dx).

struct P {
    // the size of the rows' picture: the output's, or in mode 2 the input's
    h: u32,
    w: u32,
    cin: u32,
    // columns: written, and in the weights
    n: u32,
    npad: u32,
    k: u32,
    modo: u32,
    cout: u32,
    piu: u32,
    somma: u32,
    // the first block of rows of this dispatch
    da: u32,
    // always 0: see the stores at the end
    zero: u32,
}

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src0: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> src1: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> wgt: array<vec4<f32>>;
// the biases, then the slopes: npad of each
@group(0) @binding(4) var<storage, read> bias: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> dst: array<f32>;

const BM: u32 = 64u;
const BN: u32 = 64u;
const BK: u32 = {{BK}}u;
const TX: u32 = 16u;
const A_ITEMS: u32 = BM * (BK / 4u);
const B_ITEMS: u32 = BK * TX;

// One scalar per invocation: two of them must not write lanes of the same vector.
var<workgroup> As: array<f32, BK * BM>;
var<workgroup> Bs: array<vec4<f32>, BK * TX>;

@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) tid: u32) {
    let m0 = (wg.x + p.da) * BM;
    let n0 = wg.y * BN;
    let tx = tid % TX;
    let ty = tid / TX;
    let hw = p.h * p.w;
    let taps = select(p.k * p.k, 1u, p.modo == 2u);
    let passo = select(1, 2, p.modo == 1u);
    let pad = select(0, i32(p.k / 2u), p.modo == 0u);
    // the picture read
    let sh = i32(p.h) * passo;
    let sw = i32(p.w) * passo;
    let c4 = p.cin / 4u;

    var acc0 = vec4<f32>(0.0);
    var acc1 = vec4<f32>(0.0);
    var acc2 = vec4<f32>(0.0);
    var acc3 = vec4<f32>(0.0);

    for (var tap = 0u; tap < taps; tap++) {
        let dy = i32(tap / p.k) - pad;
        let dx = i32(tap % p.k) - pad;
        for (var ci0 = 0u; ci0 < p.cin; ci0 += BK) {
            for (var item = tid; item < A_ITEMS; item += 256u) {
                let ml = item / (BK / 4u);
                let q = item % (BK / 4u);
                let m = m0 + ml;
                var v = vec4<f32>(0.0);
                if (m < hw) {
                    let y = i32(m / p.w) * passo + dy;
                    let x = i32(m % p.w) * passo + dx;
                    if (y >= 0 && y < sh && x >= 0 && x < sw) {
                        let i = u32(y * sw + x) * c4 + ci0 / 4u + q;
                        v = src0[i];
                        if (p.piu != 0u) {
                            v += src1[i];
                        }
                    }
                }
                let base = q * 4u * BM + ml;
                As[base] = v.x;
                As[base + BM] = v.y;
                As[base + 2u * BM] = v.z;
                As[base + 3u * BM] = v.w;
            }
            for (var item = tid; item < B_ITEMS; item += 256u) {
                let riga = tap * p.cin + ci0 + item / TX;
                Bs[item] = wgt[(riga * p.npad + n0) / 4u + item % TX];
            }
            workgroupBarrier();
            for (var kk = 0u; kk < BK; kk++) {
                let ai = kk * BM + ty * 4u;
                let a = vec4<f32>(As[ai], As[ai + 1u], As[ai + 2u], As[ai + 3u]);
                let b = Bs[kk * TX + tx];
                acc0 += a.x * b;
                acc1 += a.y * b;
                acc2 += a.z * b;
                acc3 += a.w * b;
            }
            workgroupBarrier();
        }
    }

    let n = n0 + tx * 4u;
    if (n >= p.n) {
        return;
    }
    let bv = bias[n / 4u];
    let pendenza = bias[(p.npad + n) / 4u];
    // Stored one by one, `uno` apart: some drivers get the merged store wrong (see `nn_conv.wgsl`).
    let uno = 1u + p.zero;
    for (var i = 0u; i < 4u; i++) {
        let m = m0 + ty * 4u + i;
        if (m >= hw) {
            continue;
        }
        var v = bv;
        if (i == 0u) { v += acc0; } else if (i == 1u) { v += acc1; } else if (i == 2u) { v += acc2; } else { v += acc3; }
        v = select(v * pendenza, v, v >= vec4<f32>(0.0));
        var o = m * p.n + n;
        if (p.modo == 2u) {
            let q = n / p.cout;
            let pixel = (2u * (m / p.w) + q / 2u) * (2u * p.w) + 2u * (m % p.w) + q % 2u;
            o = pixel * p.cout + n % p.cout;
        }
        if (p.somma != 0u) {
            v += src1[o / 4u];
        }
        dst[o] = v.x;
        dst[o + uno] = v.y;
        dst[o + 2u * uno] = v.z;
        dst[o + 3u * uno] = v.w;
    }
}
