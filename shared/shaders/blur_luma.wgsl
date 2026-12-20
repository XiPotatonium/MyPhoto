// 1/8 降采样亮度提取与可分离 9-tap 高斯模糊（供局部高光/阴影使用）。
// 预览（WebGPU）与导出（Rust wgpu）物理共享同一份文件。

struct BlurUniforms {
    // xy = 采样步长 (1/width, 1/height) * direction, z = film_mode (0=positive, 1=negative), w = unused
    step_and_mode: vec4<f32>,
    // xyz = 负片片基 RGB, w = unused
    film_base: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: BlurUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vid];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn srgb_oetf_unit(v: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn srgb_eotf_unit(v: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn sample_luma(uv: vec2<f32>) -> f32 {
    var rgb = max(textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb, vec3<f32>(0.0));
    if (u.step_and_mode.z > 0.5) {
        let base = max(u.film_base.xyz, vec3<f32>(0.02));
        let t = clamp(rgb / base, vec3<f32>(0.0), vec3<f32>(1.0));
        rgb = vec3<f32>(
            srgb_eotf_unit(1.0 - srgb_oetf_unit(t.r)),
            srgb_eotf_unit(1.0 - srgb_oetf_unit(t.g)),
            srgb_eotf_unit(1.0 - srgb_oetf_unit(t.b)),
        );
    }
    // Display P3 线性亮度权重
    return 0.228975 * rgb.r + 0.691739 * rgb.g + 0.079287 * rgb.b;
}

// Pass 1：从源图提取线性亮度并执行水平 9-tap 高斯模糊
@fragment
fn fs_luma_h(in: VsOut) -> @location(0) vec4<f32> {
    let step = u.step_and_mode.xy;
    let w0 = 0.227027;
    let w1 = 0.1945946;
    let w2 = 0.1216216;
    let w3 = 0.054054;
    let w4 = 0.016216;

    var acc = sample_luma(in.uv) * w0;
    acc += (sample_luma(in.uv + step * 1.0) + sample_luma(in.uv - step * 1.0)) * w1;
    acc += (sample_luma(in.uv + step * 2.0) + sample_luma(in.uv - step * 2.0)) * w2;
    acc += (sample_luma(in.uv + step * 3.0) + sample_luma(in.uv - step * 3.0)) * w3;
    acc += (sample_luma(in.uv + step * 4.0) + sample_luma(in.uv - step * 4.0)) * w4;
    return vec4<f32>(acc, acc, acc, 1.0);
}

// Pass 2：垂直 9-tap 高斯模糊，输出最终局部亮度参考图
@fragment
fn fs_blur_v(in: VsOut) -> @location(0) vec4<f32> {
    let step = u.step_and_mode.xy;
    let w0 = 0.227027;
    let w1 = 0.1945946;
    let w2 = 0.1216216;
    let w3 = 0.054054;
    let w4 = 0.016216;

    var acc = textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).r * w0;
    acc += (
        textureSampleLevel(src_tex, lin_sampler, in.uv + step * 1.0, 0.0).r +
        textureSampleLevel(src_tex, lin_sampler, in.uv - step * 1.0, 0.0).r
    ) * w1;
    acc += (
        textureSampleLevel(src_tex, lin_sampler, in.uv + step * 2.0, 0.0).r +
        textureSampleLevel(src_tex, lin_sampler, in.uv - step * 2.0, 0.0).r
    ) * w2;
    acc += (
        textureSampleLevel(src_tex, lin_sampler, in.uv + step * 3.0, 0.0).r +
        textureSampleLevel(src_tex, lin_sampler, in.uv - step * 3.0, 0.0).r
    ) * w3;
    acc += (
        textureSampleLevel(src_tex, lin_sampler, in.uv + step * 4.0, 0.0).r +
        textureSampleLevel(src_tex, lin_sampler, in.uv - step * 4.0, 0.0).r
    ) * w4;
    return vec4<f32>(acc, acc, acc, 1.0);
}
