// MyPhoto 胶片非破坏调色核心管线（Linear Display P3 工作空间）。
// 预览（前端 WebGPU）与全尺寸导出（后端 Rust wgpu）物理共享同一份源码。
//
// 管线顺序：
//   1. 胶片源输入模式（正片直通 / 负片线性反相 + 片基校正）
//   2. 白平衡（色温 + 色调 + 吸管残余增益，线性域）
//   3. 曝光（线性域 2^EV）
//   4. 局部高光 / 阴影（1/8 降采样高斯局部亮度蒙版，线性域保色相）
//   5. 白色 / 黑色色阶端点（线性域，保留 >1.0 HDR 尾部）
//   6. 连续扩展感知域映射（C1 连续可逆，绝不截断 >1.0）
//   7. 对比度（自适应中灰 pivot S 曲线）
//   8. 四通道单调三次曲线（1024x1 RGBA16F LUT，>1.0 切线斜率平滑外推）
//   9. OKLab 自然饱和度 / 饱和度（保色相不飘移）
//  10. 胶片 HDR 高光扩展（与 hdr_service.rs 完全同源的 Lightroom 标定曲线）
//  11. 输出分支（WebGPU Extended Display P3 HDR / 直方图线性帧 / 导出 MRT 双目标）

struct DevelopUniforms {
    // [0] xyz = 负片片基线性 RGB, w = film_mode (0.0=positive, 1.0=negative_linear)
    film_base_mode: vec4<f32>,
    // [1] xyz = 最终白平衡线性增益（按 G 归一）, w = exp2(exposure_ev)
    wb_and_exposure: vec4<f32>,
    // [2] x = contrast (-1..1), y = highlights (-1..1), z = shadows (-1..1), w = whites (-1..1)
    tone_a: vec4<f32>,
    // [3] x = blacks (-1..1), y = vibrance (-1..1), z = saturation (-1..1), w = contrast_pivot (默认 0.46)
    tone_b: vec4<f32>,
    // [4] x = hdr_enabled (0/1), y = hdr_strength (0..2), z = hdr_headroom_stops (0.5..4), w = source_is_hdr (0/1)
    hdr_ctrl: vec4<f32>,
    // [5] x = preserve_hue (0/1), y = bypass_edits (0/1), z = show_clipping (0/1), w = hdr_canvas_active (0/1)
    flags: vec4<f32>,
    // [6] 曲线在 x=1.0 处的切线斜率 (rgb, red, green, blue)，供 HDR >1.0 平滑外推
    curve_slopes: vec4<f32>,
    // [7] 采样映射子矩形：xy = uv_origin, zw = uv_size（用于裁切或导出 tile 偏移）
    uv_rect: vec4<f32>,
    // [8] 几何旋转与翻转：x = cos(angle), y = sin(angle), z = flip_x (+1/-1), w = flip_y (+1/-1)
    geom_rot: vec4<f32>,
    // [9] x = src_aspect (w/h), y = dst_aspect (w/h), z = crop_overlay_mode (0=应用裁切, 1=展示全图+暗化裁切外), w = dither_seed
    view_info: vec4<f32>,
    // [10] 当前裁剪框（仅 crop_overlay_mode==1 时用于高亮/暗化区分）：xy = crop_min, zw = crop_max
    crop_bounds: vec4<f32>,
    // [11] 视口缩放和平移（仅预览用）：x = scale_x, y = scale_y, z = offset_x, w = offset_y（NDC 空间）
    viewport_xform: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: DevelopUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var luma_tex: texture_2d<f32>;
@group(0) @binding(3) var lut_tex: texture_2d<f32>;
@group(0) @binding(4) var lin_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// 全屏三角形（导出与直方图降采样路径）
@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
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

// 预览四边形（按 viewport_xform 精确控制画布内的缩放和平移，图像外背景透明/由底层呈现）
@vertex
fn vs_preview(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let c = corners[vid];
    let ndc = vec2<f32>(
        c.x * u.viewport_xform.x + u.viewport_xform.z,
        c.y * u.viewport_xform.y + u.viewport_xform.w,
    );
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    return out;
}

// ── 色彩传输函数 ─────────────────────────────────────────────────────────────

// Display P3 / sRGB 扩展 OETF（严格覆盖 [0, +inf)，在 x=1.0 处等于 1.0）
fn extended_srgb_oetf_scalar(v: f32) -> f32 {
    let x = max(v, 0.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn extended_srgb_oetf(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        extended_srgb_oetf_scalar(c.r),
        extended_srgb_oetf_scalar(c.g),
        extended_srgb_oetf_scalar(c.b),
    );
}

// 管线内部感知域编码（[0,1] 精确等于 sRGB OETF，>1.0 以 C1 导数 0.4395833 线性延伸，严格可逆）
const EXT_SLOPE: f32 = 0.43958333;

fn encode_ext_scalar(v: f32) -> f32 {
    if (v <= 0.0) {
        return 0.0;
    }
    if (v <= 0.0031308) {
        return v * 12.92;
    }
    if (v <= 1.0) {
        return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
    }
    return 1.0 + (v - 1.0) * EXT_SLOPE;
}

fn decode_ext_scalar(v: f32) -> f32 {
    if (v <= 0.0) {
        return 0.0;
    }
    if (v <= 0.04045) {
        return v / 12.92;
    }
    if (v <= 1.0) {
        return pow((v + 0.055) / 1.055, 2.4);
    }
    return 1.0 + (v - 1.0) / EXT_SLOPE;
}

fn encode_ext(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        encode_ext_scalar(c.r),
        encode_ext_scalar(c.g),
        encode_ext_scalar(c.b),
    );
}

fn decode_ext(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        decode_ext_scalar(c.r),
        decode_ext_scalar(c.g),
        decode_ext_scalar(c.b),
    );
}

// Display P3 线性亮度
fn p3_luma(rgb: vec3<f32>) -> f32 {
    return 0.228975 * rgb.r + 0.691739 * rgb.g + 0.079287 * rgb.b;
}

// ── Linear Display P3 <-> OKLab（精确 D65 矩阵）─────────────────────────────

fn linear_p3_to_oklab(c: vec3<f32>) -> vec3<f32> {
    let l = max(0.4813989 * c.r + 0.4621210 * c.g + 0.0564801 * c.b, 0.0);
    let m = max(0.2288332 * c.r + 0.6532263 * c.g + 0.1179405 * c.b, 0.0);
    let s = max(0.0840203 * c.r + 0.1922592 * c.g + 0.7237205 * c.b, 0.0);

    let l_ = pow(l, 1.0 / 3.0);
    let m_ = pow(m, 1.0 / 3.0);
    let s_ = pow(s, 1.0 / 3.0);

    return vec3<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    );
}

fn oklab_to_linear_p3(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    return max(vec3<f32>(
         3.1277694 * l - 2.2571355 * m + 0.1293661 * s,
        -1.0910099 * l + 2.4133398 * m - 0.3223299 * s,
        -0.0260109 * l - 0.5080425 * m + 1.5340534 * s,
    ), vec3<f32>(0.0));
}

// ── 曲线 LUT 采样（>1.0 切线平滑外推，绝不截断 HDR）─────────────────────────

fn sample_curve_channel(x: f32, ch: i32, slope: f32) -> f32 {
    if (x <= 0.0) {
        let v0 = textureSampleLevel(lut_tex, lin_sampler, vec2<f32>(0.5 / 1024.0, 0.5), 0.0);
        if (ch == 0) { return v0.r; }
        if (ch == 1) { return v0.g; }
        if (ch == 2) { return v0.b; }
        return v0.a;
    }
    if (x <= 1.0) {
        let u_coord = x * (1023.0 / 1024.0) + (0.5 / 1024.0);
        let v = textureSampleLevel(lut_tex, lin_sampler, vec2<f32>(u_coord, 0.5), 0.0);
        if (ch == 0) { return v.r; }
        if (ch == 1) { return v.g; }
        if (ch == 2) { return v.b; }
        return v.a;
    }
    let v1 = textureSampleLevel(lut_tex, lin_sampler, vec2<f32>(1023.5 / 1024.0, 0.5), 0.0);
    var end_val = v1.a;
    if (ch == 0) { end_val = v1.r; }
    else if (ch == 1) { end_val = v1.g; }
    else if (ch == 2) { end_val = v1.b; }
    return end_val + max(slope, 0.12) * (x - 1.0);
}

// ── Lightroom 标定胶片高光扩展曲线（与 hdr_service.rs 完全同源）─────────────

fn film_hdr_gain_stops(luma: f32) -> f32 {
    let x = clamp(luma, 0.0, 1.0);
    if (x <= 0.30) { return 0.0; }
    if (x <= 0.40) { return mix(0.000, 0.013, (x - 0.30) / 0.10); }
    if (x <= 0.50) { return mix(0.013, 0.062, (x - 0.40) / 0.10); }
    if (x <= 0.60) { return mix(0.062, 0.147, (x - 0.50) / 0.10); }
    if (x <= 0.70) { return mix(0.147, 0.295, (x - 0.60) / 0.10); }
    if (x <= 0.80) { return mix(0.295, 0.464, (x - 0.70) / 0.10); }
    if (x <= 0.90) { return mix(0.464, 0.715, (x - 0.80) / 0.10); }
    return mix(0.715, 0.950, (x - 0.90) / 0.10);
}

// 柔和 SDR 软限幅：仅当像素确实超过 1.0（真 HDR 高光）时，将超额部分平滑肩部压缩至 1.0，
// 保证普通 SDR 照片的 [0.0, 1.0]（含纯白 1.0）100% 严格恒等不被压灰。
fn soft_rolloff_sdr(rgb: vec3<f32>) -> vec3<f32> {
    let pos = max(rgb, vec3<f32>(0.0));
    let mx = max(pos.r, max(pos.g, pos.b));
    if (mx <= 1.0) {
        return pos;
    }
    // 超过 1.0 的像素按 Reinhard-like 软肩压回 <= 1.0，保色相
    let excess = mx - 1.0;
    let compressed = 0.90 + 0.10 * (1.0 - 1.0 / (1.0 + excess * 2.5));
    // 在 mx ∈ (1.0, 1.25] 之间平滑过渡，避免 1.0 处跳变
    let blend = smoothstep(1.0, 1.35, mx);
    let mapped_mx = mix(min(mx, 1.0), compressed, blend);
    return pos * (mapped_mx / max(mx, 1e-5));
}

// ── 几何 UV 映射（支持旋转 90° + 拉直微调 + 翻转 + 裁切/Tile 偏移）───────────

struct SampleCoord {
    uv: vec2<f32>,
    raw_uv: vec2<f32>,
    in_bounds: bool,
    in_crop: bool,
};

fn compute_sample_coord(frag_uv: vec2<f32>) -> SampleCoord {
    // 将 [0,1] 映射到当前展示子区域（应用裁切时为 crop rect，导出 tile 时为 tile rect）
    let mapped = u.uv_rect.xy + frag_uv * u.uv_rect.zw;

    // 裁切蒙版判定（仅 crop_overlay_mode == 1 时展示全图并暗化裁切框外）
    let in_crop = mapped.x >= u.crop_bounds.x && mapped.x <= u.crop_bounds.z &&
                  mapped.y >= u.crop_bounds.y && mapped.y <= u.crop_bounds.w;

    // 以图像中心 (0.5, 0.5) 做宽高比校正后的逆旋转与翻转
    var p = mapped - vec2<f32>(0.5, 0.5);
    p.x *= u.geom_rot.z;
    p.y *= u.geom_rot.w;

    // 统一在以 src_h 为单位 1 的等距物理空间中旋转（横竖图 90°/270° 与拉直均严格保形）
    let src_aspect = max(u.view_info.x, 1e-4);
    let rot_scale_y = max(u.view_info.y, 1e-4);
    let rot_scale_x = src_aspect / rot_scale_y;
    let phys = vec2<f32>(p.x * rot_scale_x, p.y * rot_scale_y);
    let cos_a = u.geom_rot.x;
    let sin_a = u.geom_rot.y;
    let rot = vec2<f32>(
        phys.x * cos_a + phys.y * sin_a,
        -phys.x * sin_a + phys.y * cos_a,
    );
    let src_uv = vec2<f32>(rot.x / src_aspect, rot.y) + vec2<f32>(0.5, 0.5);
    let in_bounds = src_uv.x >= 0.0 && src_uv.x <= 1.0 && src_uv.y >= 0.0 && src_uv.y <= 1.0;

    return SampleCoord(clamp(src_uv, vec2<f32>(0.0), vec2<f32>(1.0)), src_uv, in_bounds, in_crop);
}

// ── 主调色核心（同时返回 SDR 线性基图与 HDR 线性最终光强）────────────────────

struct PipelineResult {
    sdr_lin: vec3<f32>,
    hdr_lin: vec3<f32>,
};

fn evaluate_pipeline(uv: vec2<f32>, src_rgb: vec3<f32>) -> PipelineResult {
    var rgb = max(src_rgb, vec3<f32>(0.0));
    let local_luma = max(textureSampleLevel(luma_tex, lin_sampler, uv, 0.0).r, 0.0);

    // 前后对比模式（按住 `\` 键）：直接呈现未编辑原图
    if (u.flags.y > 0.5) {
        return PipelineResult(soft_rolloff_sdr(rgb), rgb);
    }

    // 1. 胶片负片线性反相（面向 3F / 16-bit 原始负片扫描）
    if (u.film_base_mode.w > 0.5) {
        let base = max(u.film_base_mode.xyz, vec3<f32>(0.02));
        let t = clamp(rgb / base, vec3<f32>(0.0), vec3<f32>(1.0));
        let inv_enc = vec3<f32>(1.0) - encode_ext(t);
        rgb = decode_ext(clamp(inv_enc, vec3<f32>(0.0), vec3<f32>(1.0)));
    }

    // 2. 白平衡（色温 + 色调 + 吸管增益）
    rgb = max(rgb * u.wb_and_exposure.xyz, vec3<f32>(0.0));

    // 3. 曝光（线性 2^EV）
    rgb = rgb * u.wb_and_exposure.w;

    // 4. 局部高光 / 阴影（基于 1/8 降采样局部亮度蒙版，保色相）
    let highlights = u.tone_a.y;
    let shadows = u.tone_a.z;
    if (abs(highlights) > 1e-4 || abs(shadows) > 1e-4) {
        let cur_y = p3_luma(rgb);
        // 混合当前亮度与局部模糊亮度，兼顾立体反差且无光晕
        let ref_y = mix(cur_y, local_luma * u.wb_and_exposure.w, 0.62);
        let log_y = log2(max(ref_y, 1e-5));
        let w_s = 1.0 - smoothstep(-5.0, -0.6, log_y);
        let w_h = smoothstep(-0.3, 1.3, log_y);
        let gain_stops = shadows * 2.0 * w_s + highlights * 1.55 * w_h;
        rgb = rgb * exp2(gain_stops);
    }

    // 5. 白色 / 黑色色阶端点（线性域，平滑保护 HDR 尾部）
    let whites = u.tone_a.w;
    let blacks = u.tone_b.x;
    if (abs(whites) > 1e-4 || abs(blacks) > 1e-4) {
        // 黑色：暗部黑位偏移（-1..1 对应 ±0.035 线性黑位），正值抬黑、负值压黑
        let b_shift = blacks * 0.035;
        // 白色：高光白点缩放（-1..1 对应约 ±0.85 stop 白场拉伸）
        let w_scale = exp2(whites * 0.72);
        let y = p3_luma(rgb);
        let black_w = 1.0 - smoothstep(0.0, 0.22, y);
        rgb = max(rgb * w_scale + vec3<f32>(b_shift * black_w), vec3<f32>(0.0));
    }

    // 6. 进入 C1 连续扩展感知域（不截断 >1.0）
    var enc = encode_ext(rgb);

    // 7. 对比度（围绕自适应中灰 pivot 的平滑 S 曲线）
    let contrast = u.tone_a.x;
    if (abs(contrast) > 1e-4) {
        let pivot = u.tone_b.w;
        let k = contrast * 0.55;
        enc = vec3<f32>(
            apply_contrast_scalar(enc.r, pivot, contrast, k),
            apply_contrast_scalar(enc.g, pivot, contrast, k),
            apply_contrast_scalar(enc.b, pivot, contrast, k),
        );
    }

    // 8. 四通道单调三次曲线（先主 RGB，再 R/G/B 独立通道；>1.0 斜率外推）
    let rgb_direct = vec3<f32>(
        sample_curve_channel(enc.r, 0, u.curve_slopes.x),
        sample_curve_channel(enc.g, 0, u.curve_slopes.x),
        sample_curve_channel(enc.b, 0, u.curve_slopes.x),
    );
    if (u.flags.x > 0.5) {
        // 保色相主曲线：结合亮度映射与通道差，支持黑点上抬胶片褪黑且恒等精确
        let y_in = p3_luma(enc);
        let y_out = sample_curve_channel(y_in, 0, u.curve_slopes.x);
        let ratio = clamp(y_out / max(y_in, 1e-4), 0.35, 1.65);
        let hue_preserved = vec3<f32>(y_out) + (enc - vec3<f32>(y_in)) * mix(1.0, ratio, 0.35);
        enc = max(mix(rgb_direct, hue_preserved, 0.65), vec3<f32>(0.0));
    } else {
        enc = max(rgb_direct, vec3<f32>(0.0));
    }

    enc = max(vec3<f32>(
        sample_curve_channel(enc.r, 1, u.curve_slopes.y),
        sample_curve_channel(enc.g, 2, u.curve_slopes.z),
        sample_curve_channel(enc.b, 3, u.curve_slopes.w),
    ), vec3<f32>(0.0));

    // 转回 Linear Display P3
    rgb = decode_ext(enc);

    // 9. OKLab 自然饱和度 & 饱和度（保色相不飘移）
    let vibrance = u.tone_b.y;
    let saturation = u.tone_b.z;
    if (abs(vibrance) > 1e-4 || abs(saturation) > 1e-4) {
        // HDR >1.0 先按峰值归一到 <=1 做 OKLab 色度缩放，再乘回，避免极亮高光立方根失真
        let peak = max(1.0, max(rgb.r, max(rgb.g, rgb.b)));
        var lab = linear_p3_to_oklab(rgb / peak);
        let chroma = length(lab.yz);
        // 自然饱和度：低饱和区域权重更高，保护高饱和/肤色不过冲
        let vib_weight = 1.0 - smoothstep(0.02, 0.26, chroma);
        let sat_factor = max(0.0, (1.0 + saturation) * (1.0 + vibrance * 0.85 * vib_weight));
        lab.y *= sat_factor;
        lab.z *= sat_factor;
        rgb = oklab_to_linear_p3(lab) * peak;
    }

    // 10. 胶片 HDR 高光扩展 / 原生 HDR 控制
    let hdr_enabled = u.hdr_ctrl.x > 0.5;
    let hdr_strength = u.hdr_ctrl.y;
    let hdr_headroom = u.hdr_ctrl.z;
    let source_is_hdr = u.hdr_ctrl.w > 0.5;

    let base_sdr = soft_rolloff_sdr(rgb);
    var final_hdr = rgb;

    if (hdr_enabled) {
        if (!source_is_hdr) {
            // 胶片 SDR（16-bit TIF / 3F / BMP / JPG）实时按 Lightroom 标定曲线扩展高光；
            // 同时保留 base_sdr 作为 Ultra HDR 导出的无损 SDR 基础图，SDR 屏幕观感 100% 准确。
            let y = p3_luma(base_sdr);
            let stops = min(film_hdr_gain_stops(y) * hdr_strength, hdr_headroom);
            final_hdr = max(rgb, vec3<f32>(0.0)) * exp2(stops);
        } else {
            // 原生 Ultra HDR：按 strength 缩放超出 1.0 的增益部分，strength == 1.0 严格保留原样
            let y = p3_luma(rgb);
            if (y > 1.0) {
                let orig_stops = log2(y);
                let target_stops = min(orig_stops * hdr_strength, hdr_headroom);
                final_hdr = rgb * exp2(target_stops - orig_stops);
            }
        }
    } else if (source_is_hdr) {
        // 关闭 HDR 开关时将原生 HDR 柔和软限幅至 SDR
        final_hdr = base_sdr;
    }

    return PipelineResult(max(base_sdr, vec3<f32>(0.0)), max(final_hdr, vec3<f32>(0.0)));
}

// 单通道对比度 S 曲线（[0,1] 三次平滑 S 形，>1.0 平滑延展）
fn apply_contrast_scalar(v: f32, pivot: f32, contrast: f32, k: f32) -> f32 {
    if (v <= 1.0) {
        let centered = v - pivot;
        let s_shape = centered * (1.0 - v) * v * 4.0;
        return clamp(v + k * s_shape, 0.0, 1.0);
    }
    return 1.0 + (v - 1.0) * (1.0 + contrast * 0.18);
}

// ── TPDF 蓝/三角抖动（用于 8-bit 导出彻底消除色带）──────────────────────────

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    let d = dot(p3, p3.yzx + vec3<f32>(33.33));
    p3 += vec3<f32>(d);
    return fract((p3.x + p3.y) * p3.z);
}

fn tpdf_dither(pos: vec2<f32>) -> f32 {
    let r1 = hash12(pos + vec2<f32>(u.view_info.w, 17.3));
    let r2 = hash12(pos + vec2<f32>(u.view_info.w + 41.7, 91.1));
    return (r1 - r2) / 255.0;
}

// ── 片元入口 1：WebGPU 实时 HDR / Display P3 预览 ────────────────────────────

@fragment
fn fs_preview(in: VsOut) -> @location(0) vec4<f32> {
    let sc = compute_sample_coord(in.uv);
    // 在 uniform 控制流内使用未裁切 UV 的屏幕导数，启用完整 GPU Mipmap 金字塔 + 各向异性过滤；
    // 0.85 轻度负 LOD 偏置（约 -0.23 mip 级）让 Fit 视图保留胶片微反差锐度且无摩尔纹。
    let ddx = dpdx(sc.raw_uv) * 0.85;
    let ddy = dpdy(sc.raw_uv) * 0.85;
    let src_rgb = textureSampleGrad(src_tex, lin_sampler, sc.uv, ddx, ddy).rgb;
    if (!sc.in_bounds) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let res = evaluate_pipeline(sc.uv, src_rgb);

    // 若画布未能开启 extended HDR（例如 SDR 屏幕），在显示前退回 SDR 基图预览
    var lin = select(res.sdr_lin, res.hdr_lin, u.flags.w > 0.5 || u.hdr_ctrl.x < 0.5);

    var out_enc = extended_srgb_oetf(lin);

    // 高光溢出（红）与暗部死黑（蓝）裁切警示（快捷键 J）
    if (u.flags.z > 0.5) {
        let clip_hi = select(0.999, exp2(u.hdr_ctrl.z) - 0.01, u.hdr_ctrl.x > 0.5);
        if (lin.r >= clip_hi || lin.g >= clip_hi || lin.b >= clip_hi) {
            out_enc = vec3<f32>(1.0, 0.16, 0.12);
        } else if (lin.r <= 0.0001 && lin.g <= 0.0001 && lin.b <= 0.0001) {
            out_enc = vec3<f32>(0.12, 0.42, 1.0);
        }
    }

    // 裁剪编辑模式下暗化裁切框外区域
    if (u.view_info.z > 0.5 && !sc.in_crop) {
        out_enc *= 0.34;
    }

    return vec4<f32>(out_enc, 1.0);
}

// ── 片元入口 2：直方图小帧（输出最终 Linear Display P3，保留 >1.0 HDR）────────

@fragment
fn fs_work_linear(in: VsOut) -> @location(0) vec4<f32> {
    let sc = compute_sample_coord(in.uv);
    let ddx = dpdx(sc.raw_uv);
    let ddy = dpdy(sc.raw_uv);
    let src_rgb = textureSampleGrad(src_tex, lin_sampler, sc.uv, ddx, ddy).rgb;
    if (!sc.in_bounds) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let res = evaluate_pipeline(sc.uv, src_rgb);
    return vec4<f32>(res.hdr_lin, 1.0);
}

// ── 片元入口 3：Rust wgpu 全尺寸分块导出（MRT 双目标同时产出 HDR 线性 + 抖动 SDR）

struct ExportOut {
    @location(0) hdr_linear: vec4<f32>,
    @location(1) sdr_encoded: vec4<f32>,
};

@fragment
fn fs_export(in: VsOut) -> ExportOut {
    let sc = compute_sample_coord(in.uv);
    var res = PipelineResult(vec3<f32>(0.0), vec3<f32>(0.0));
    if (sc.in_bounds) {
        let src_rgb = textureSampleLevel(src_tex, lin_sampler, sc.uv, 0.0).rgb;
        res = evaluate_pipeline(sc.uv, src_rgb);
    }

    // SDR 目标：对 sdr_lin 编码至 Display P3 后加 ±0.5 LSB TPDF 抖动
    let dither = tpdf_dither(in.pos.xy);
    let sdr_enc = clamp(extended_srgb_oetf(res.sdr_lin) + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));

    var out: ExportOut;
    out.hdr_linear = vec4<f32>(res.hdr_lin, 1.0);
    out.sdr_encoded = vec4<f32>(sdr_enc, 1.0);
    return out;
}
