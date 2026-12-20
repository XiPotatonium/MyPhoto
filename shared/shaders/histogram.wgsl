// SDR + HDR 双分区实时直方图 Compute Shader（WebGPU）。
//
// 分箱定义（每通道 384 bins，4 通道依次存放：R / G / B / Luma，共 1536 × u32）：
// - [0..256)  : SDR 区间 [0.0, 1.0]，按 sRGB/Display P3 感知编码域均匀分布
// - [256..384): HDR 区间 (1.0, 16.0] (+0..+4 EV)，按 log2(val) / 4.0 对数均匀分布

@group(0) @binding(0) var work_tex: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>>;

const SDR_BINS: u32 = 256u;
const HDR_BINS: u32 = 128u;
const TOTAL_BINS: u32 = 384u;

fn srgb_oetf_unit(v: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn value_to_bin(v: f32) -> u32 {
    if (v <= 0.0) {
        return 0u;
    }
    if (v <= 1.0) {
        let enc = srgb_oetf_unit(v);
        return min(u32(enc * 255.0 + 0.5), SDR_BINS - 1u);
    }
    let stops = clamp(log2(v), 0.0, 4.0);
    let hdr_idx = min(u32((stops / 4.0) * f32(HDR_BINS - 1u) + 0.5), HDR_BINS - 1u);
    return SDR_BINS + hdr_idx;
}

@compute @workgroup_size(16, 16)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(work_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let px = textureLoad(work_tex, vec2<i32>(i32(gid.x), i32(gid.y)), 0);
    // 跳过旋转/边界外的透明像素
    if (px.a < 0.5) {
        return;
    }

    let r = max(px.r, 0.0);
    let g = max(px.g, 0.0);
    let b = max(px.b, 0.0);
    let y = 0.228975 * r + 0.691739 * g + 0.079287 * b;

    let br = value_to_bin(r);
    let bg = value_to_bin(g);
    let bb = value_to_bin(b);
    let by = value_to_bin(y);

    atomicAdd(&bins[br], 1u);
    atomicAdd(&bins[TOTAL_BINS + bg], 1u);
    atomicAdd(&bins[TOTAL_BINS * 2u + bb], 1u);
    atomicAdd(&bins[TOTAL_BINS * 3u + by], 1u);
}
