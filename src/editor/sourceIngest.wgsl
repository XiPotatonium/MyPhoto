// WebGPU 编辑源一次性 Ingest 线性化 + 高锐度线性光 Mipmap 金字塔生成着色器。
//
// 1. `fs_ingest_u8` / `fs_ingest_u16`：
//    将 Rust `editsrc://` 传来的无损紧凑 `RGBA8` 或 `RGBA16U` 在 GPU 上 (<1ms) 精确转换为
//    Linear Display P3 `rgba16float`（写入 `srcTex` Mip 0），零 CPU 浮点与 f16 打包开销。
// 2. `fs_downsample_mip`：
//    在线性光域（Linear Display P3）用 4×4 Mitchell-Netravali (B=1/3, C=1/3) 滤波核逐级生成
//    Mipmap 金字塔，兼顾奇偶尺寸精确对齐、极高锐度与零 HDR 振铃。

struct IngestUniforms {
    // 1u = 输入为 sRGB（需乘 sRGB→Display P3 矩阵）；0u = 输入已是 Display P3 编码域
    src_is_srgb: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(positions[vid], 0.0, 1.0);
    return out;
}

fn srgb_eotf_scalar(v: f32) -> f32 {
    let x = max(v, 0.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn encoded_to_linear_p3(enc: vec3<f32>, is_srgb: u32) -> vec3<f32> {
    let r = srgb_eotf_scalar(enc.r);
    let g = srgb_eotf_scalar(enc.g);
    let b = srgb_eotf_scalar(enc.b);
    if (is_srgb == 0u) {
        return vec3<f32>(r, g, b);
    }
    return vec3<f32>(
        0.8224620 * r + 0.1775380 * g,
        0.0331942 * r + 0.9668058 * g,
        0.0170826 * r + 0.0723974 * g + 0.9105200 * b,
    );
}

// ── 入口 1：8-bit 无损源图 (`rgba8unorm`) → Linear Display P3 Mip 0 ──────────

@group(0) @binding(0) var<uniform> ingest_u: IngestUniforms;
@group(0) @binding(1) var raw_u8_tex: texture_2d<f32>;

@fragment
fn fs_ingest_u8(in: VsOut) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(in.pos.xy);
    let enc = textureLoad(raw_u8_tex, coord, 0).rgb;
    let lin = encoded_to_linear_p3(enc, ingest_u.src_is_srgb);
    return vec4<f32>(lin, 1.0);
}

// ── 入口 2：16-bit 无损源图 (`rgba16uint`) → Linear Display P3 Mip 0 ─────────

@group(0) @binding(2) var raw_u16_tex: texture_2d<u32>;

@fragment
fn fs_ingest_u16(in: VsOut) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(in.pos.xy);
    let raw = textureLoad(raw_u16_tex, coord, 0).rgb;
    let enc = vec3<f32>(raw) * (1.0 / 65535.0);
    let lin = encoded_to_linear_p3(enc, ingest_u.src_is_srgb);
    return vec4<f32>(lin, 1.0);
}

// ── 入口 3：线性光 4×4 Mitchell-Netravali Mipmap 逐级下采样 ──────────────────

struct MipUniforms {
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
};

@group(0) @binding(3) var<uniform> mip_u: MipUniforms;
@group(0) @binding(4) var prev_mip_tex: texture_2d<f32>;

// Mitchell-Netravali 立方滤波核（B = 1/3, C = 1/3）：
// 比 Box/Bilinear 明显更锐利，同时避免高光 HDR 边缘出现 Lanczos 强振铃。
fn mitchell_weight(dist: f32) -> f32 {
    let x = abs(dist);
    if (x < 1.0) {
        return (7.0 * x * x * x - 12.0 * x * x + 5.3333335) * (1.0 / 6.0);
    }
    if (x < 2.0) {
        return (-2.3333333 * x * x * x + 12.0 * x * x - 20.0 * x + 10.666667) * (1.0 / 6.0);
    }
    return 0.0;
}

@fragment
fn fs_downsample_mip(in: VsOut) -> @location(0) vec4<f32> {
    let sx = f32(mip_u.src_w) / max(f32(mip_u.dst_w), 1.0);
    let sy = f32(mip_u.src_h) / max(f32(mip_u.dst_h), 1.0);
    let cx = in.pos.x * sx - 0.5;
    let cy = in.pos.y * sy - 0.5;
    let base_x = i32(floor(cx));
    let base_y = i32(floor(cy));
    let inv_half_sx = 2.0 / max(sx, 1.0);
    let inv_half_sy = 2.0 / max(sy, 1.0);
    let max_x = i32(mip_u.src_w) - 1;
    let max_y = i32(mip_u.src_h) - 1;

    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;

    for (var dy: i32 = -1; dy <= 2; dy = dy + 1) {
        let py = clamp(base_y + dy, 0, max_y);
        let wy = mitchell_weight((f32(base_y + dy) - cy) * inv_half_sy);
        for (var dx: i32 = -1; dx <= 2; dx = dx + 1) {
            let px = clamp(base_x + dx, 0, max_x);
            let wx = mitchell_weight((f32(base_x + dx) - cx) * inv_half_sx);
            let w = wx * wy;
            let sample_rgb = textureLoad(prev_mip_tex, vec2<i32>(px, py), 0).rgb;
            acc += sample_rgb * w;
            w_sum += w;
        }
    }

    let out_rgb = max(acc / max(w_sum, 1e-5), vec3<f32>(0.0));
    return vec4<f32>(out_rgb, 1.0);
}
