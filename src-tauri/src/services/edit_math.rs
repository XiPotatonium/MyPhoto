//! 调色管线统一数学计算（色温/色调、单调三次曲线 LUT、几何裁切布局、Uniform 打包）。
//!
//! 本模块与前端 `src/editor/math.ts` 保持逐公式 100% 一致，确保 WebGPU 预览与 wgpu 导出零漂移。

use bytemuck::{Pod, Zeroable};
use half::f16;

use crate::models::edit::{CurveParams, CurvePoint, EditParams, FilmMode, GeometryParams};

pub const CURVE_LUT_SIZE: usize = 1024;

/// 与 `shared/shaders/develop.wgsl` 中的 `DevelopUniforms` 严格逐字节对齐（12 × vec4<f32> = 192 B）。
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct DevelopUniforms {
    pub film_base_mode: [f32; 4],
    pub wb_and_exposure: [f32; 4],
    pub tone_a: [f32; 4],
    pub tone_b: [f32; 4],
    pub hdr_ctrl: [f32; 4],
    pub flags: [f32; 4],
    pub curve_slopes: [f32; 4],
    pub uv_rect: [f32; 4],
    pub geom_rot: [f32; 4],
    pub view_info: [f32; 4],
    pub crop_bounds: [f32; 4],
    pub viewport_xform: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct BlurUniforms {
    pub step_and_mode: [f32; 4],
    pub film_base: [f32; 4],
}

/// 根据相对色温（-100..100）、相对色调（-100..100）及吸管残差增益，计算 Linear Display P3 线性三通道增益。
/// 全 0 且 gain_rgb == [1,1,1] 时严格返回 [1.0, 1.0, 1.0]。
pub fn compute_wb_gain_p3(temperature: f32, tint: f32, gain_rgb: [f32; 3]) -> [f32; 3] {
    let temp = temperature.clamp(-100.0, 100.0);
    let t = tint.clamp(-100.0, 100.0);

    let (tr, tg, tb) = if temp.abs() < 1e-4 && t.abs() < 1e-4 {
        (1.0f32, 1.0f32, 1.0f32)
    } else {
        // 基准 D65 = 6504K (≈ 153.75 mired)。
        // temperature > 0（暖黄）：假设场景光源偏冷（mired 变小），用参考白 / 目标光源白获得暖增益；
        // temperature < 0（冷蓝）：假设场景光源偏暖（mired 变大），获得冷增益。
        let ref_mired = 1_000_000.0f64 / 6504.0;
        let target_mired = (ref_mired - (temp as f64) * 0.52).clamp(45.0, 420.0);
        let cct = 1_000_000.0 / target_mired;
        let duv = -(t as f64) * 0.00024;

        let ref_p3 = cct_duv_to_linear_p3(6504.0, 0.0);
        let src_p3 = cct_duv_to_linear_p3(cct, duv);

        let raw_r = (ref_p3[0] / src_p3[0].max(1e-5)) as f32;
        let raw_g = (ref_p3[1] / src_p3[1].max(1e-5)) as f32;
        let raw_b = (ref_p3[2] / src_p3[2].max(1e-5)) as f32;
        let inv_g = 1.0 / raw_g.max(1e-5);
        (raw_r * inv_g, 1.0, raw_b * inv_g)
    };

    let gr = tr * gain_rgb[0].clamp(0.2, 5.0);
    let gg = tg * gain_rgb[1].clamp(0.2, 5.0);
    let gb = tb * gain_rgb[2].clamp(0.2, 5.0);
    let inv_g = 1.0 / gg.max(1e-5);
    [gr * inv_g, 1.0, gb * inv_g]
}

/// Kang (2002) 黑体轨迹多项式 + CIE 1960 uv 法向 Duv 偏移 → XYZ (Y=1) → Linear Display P3。
fn cct_duv_to_linear_p3(cct: f64, duv: f64) -> [f64; 3] {
    let t = cct.clamp(2000.0, 25000.0);
    let x = if t <= 4000.0 {
        -0.2661239e9 / (t * t * t) - 0.2343589e6 / (t * t) + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / (t * t * t) + 2.1070379e6 / (t * t) + 0.2226347e3 / t + 0.240390
    };
    let y = if t <= 2222.0 {
        -1.1063814 * x * x * x - 1.34811020 * x * x + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x * x * x - 5.87338670 * x * x + 3.75112997 * x - 0.37001483
    };

    // 转到 CIE 1960 (u, v) 沿等温线法向施加 Duv 绿-品红偏移
    let denom = (-2.0 * x + 12.0 * y + 3.0).max(1e-6);
    let u = 4.0 * x / denom;
    let v = 6.0 * y / denom;

    // 数值求黑体轨迹切向量，旋转 90° 得等温线方向
    let dt = t * 0.002;
    let t2 = (t + dt).min(25000.0);
    let x2 = if t2 <= 4000.0 {
        -0.2661239e9 / (t2 * t2 * t2) - 0.2343589e6 / (t2 * t2) + 0.8776956e3 / t2 + 0.179910
    } else {
        -3.0258469e9 / (t2 * t2 * t2) + 2.1070379e6 / (t2 * t2) + 0.2226347e3 / t2 + 0.240390
    };
    let y2 = if t2 <= 2222.0 {
        -1.1063814 * x2 * x2 * x2 - 1.34811020 * x2 * x2 + 2.18555832 * x2 - 0.20219683
    } else if t2 <= 4000.0 {
        -0.9549476 * x2 * x2 * x2 - 1.37418593 * x2 * x2 + 2.09137015 * x2 - 0.16748867
    } else {
        3.0817580 * x2 * x2 * x2 - 5.87338670 * x2 * x2 + 3.75112997 * x2 - 0.37001483
    };
    let denom2 = (-2.0 * x2 + 12.0 * y2 + 3.0).max(1e-6);
    let du_t = (4.0 * x2 / denom2) - u;
    let dv_t = (6.0 * y2 / denom2) - v;
    let len = (du_t * du_t + dv_t * dv_t).sqrt().max(1e-9);
    // 法向指向 +v（偏绿）
    let mut nu = -dv_t / len;
    let mut nv = du_t / len;
    if nv < 0.0 {
        nu = -nu;
        nv = -nv;
    }

    let u_off = u + nu * duv;
    let v_off = v + nv * duv;
    let d_xy = (2.0 * u_off - 8.0 * v_off + 4.0).max(1e-6);
    let xf = 3.0 * u_off / d_xy;
    let yf = (2.0 * v_off / d_xy).max(1e-5);

    let cap_x = xf / yf;
    let cap_y = 1.0;
    let cap_z = (1.0 - xf - yf) / yf;

    // XYZ (D65) -> Linear Display P3 精确矩阵
    let r = 2.493_496_9 * cap_x - 0.931_383_6 * cap_y - 0.402_710_8 * cap_z;
    let g = -0.829_489_0 * cap_x + 1.762_664_1 * cap_y + 0.023_624_7 * cap_z;
    let b = 0.035_845_8 * cap_x - 0.076_172_4 * cap_y + 0.956_884_5 * cap_z;
    [r.max(1e-4), g.max(1e-4), b.max(1e-4)]
}

/// Fritsch–Carlson 单调三次 Hermite 插值，生成单条曲线 1024 项 LUT 及 x=1.0 处外推斜率。
pub fn sample_monotone_cubic_lut(points: &[CurvePoint]) -> ([f32; CURVE_LUT_SIZE], f32) {
    let mut pts: Vec<(f32, f32)> = points
        .iter()
        .map(|p| (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)))
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));

    // 去重过近的 x 节点
    let mut clean: Vec<(f32, f32)> = Vec::with_capacity(pts.len().max(2));
    for (x, y) in pts {
        if let Some(last) = clean.last_mut() {
            if (x - last.0).abs() < 1e-4 {
                last.1 = y;
                continue;
            }
        }
        clean.push((x, y));
    }

    if clean.is_empty() {
        clean.push((0.0, 0.0));
        clean.push((1.0, 1.0));
    } else if clean.len() == 1 {
        let y = clean[0].1;
        let mut lut = [y; CURVE_LUT_SIZE];
        let _ = &mut lut;
        return (lut, 0.0);
    }

    let n = clean.len();
    let mut h = vec![0.0f32; n - 1];
    let mut delta = vec![0.0f32; n - 1];
    for i in 0..(n - 1) {
        h[i] = (clean[i + 1].0 - clean[i].0).max(1e-5);
        delta[i] = (clean[i + 1].1 - clean[i].1) / h[i];
    }

    let mut m = vec![0.0f32; n];
    m[0] = delta[0];
    m[n - 1] = delta[n - 2];
    for i in 1..(n - 1) {
        if delta[i - 1] * delta[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (delta[i - 1] + delta[i]);
        }
    }

    // Fritsch–Carlson 单调性约束，彻底防止过冲和振铃
    for i in 0..(n - 1) {
        if delta[i].abs() < 1e-6 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / delta[i];
            let b = m[i + 1] / delta[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let tau = 3.0 / s.sqrt();
                m[i] = tau * a * delta[i];
                m[i + 1] = tau * b * delta[i];
            }
        }
    }

    let mut lut = [0.0f32; CURVE_LUT_SIZE];
    let mut seg = 0usize;
    for (idx, slot) in lut.iter_mut().enumerate() {
        let x = idx as f32 / (CURVE_LUT_SIZE - 1) as f32;
        if x <= clean[0].0 {
            *slot = clean[0].1;
            continue;
        }
        if x >= clean[n - 1].0 {
            *slot = clean[n - 1].1;
            continue;
        }
        while seg + 1 < n - 1 && x > clean[seg + 1].0 {
            seg += 1;
        }
        let t = ((x - clean[seg].0) / h[seg]).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        let val = h00 * clean[seg].1
            + h10 * h[seg] * m[seg]
            + h01 * clean[seg + 1].1
            + h11 * h[seg] * m[seg + 1];
        *slot = val.clamp(0.0, 1.0);
    }

    // 计算末端切线斜率（供 >1.0 HDR 高光平滑外推）
    let end_slope = if clean[n - 1].0 >= 0.999 {
        m[n - 1].max(0.12)
    } else {
        1.0
    };
    (lut, end_slope)
}

/// 将四条曲线（RGB/R/G/B）打包成 `1024 × 1` `RGBA16F` 纹理字节流与 4 通道末端斜率。
pub fn build_curve_lut_rgba16f(curve: &CurveParams) -> (Vec<u8>, [f32; 4]) {
    let (l_rgb, s_rgb) = sample_monotone_cubic_lut(&curve.rgb);
    let (l_r, s_r) = sample_monotone_cubic_lut(&curve.red);
    let (l_g, s_g) = sample_monotone_cubic_lut(&curve.green);
    let (l_b, s_b) = sample_monotone_cubic_lut(&curve.blue);

    let mut bytes = Vec::with_capacity(CURVE_LUT_SIZE * 8);
    for i in 0..CURVE_LUT_SIZE {
        bytes.extend_from_slice(&f16::from_f32(l_rgb[i]).to_bits().to_le_bytes());
        bytes.extend_from_slice(&f16::from_f32(l_r[i]).to_bits().to_le_bytes());
        bytes.extend_from_slice(&f16::from_f32(l_g[i]).to_bits().to_le_bytes());
        bytes.extend_from_slice(&f16::from_f32(l_b[i]).to_bits().to_le_bytes());
    }
    (bytes, [s_rgb, s_r, s_g, s_b])
}

/// 计算几何旋转/裁切后的输出尺寸与 Shader 几何参数。
pub struct GeometryLayout {
    /// 旋转 90° 后的整图尺寸（未裁切前）
    #[allow(dead_code)]
    pub rotated_width: u32,
    #[allow(dead_code)]
    pub rotated_height: u32,
    /// 最终裁切输出尺寸
    pub output_width: u32,
    pub output_height: u32,
    /// 归一化裁切框 [x, y, w, h]
    pub crop_uv: [f32; 4],
    /// [cos(rad), sin(rad), flip_x, flip_y]
    pub geom_rot: [f32; 4],
    pub src_aspect: f32,
    /// `rot_h / src_h`（不交换宽高为 1.0，旋转 90°/270° 时为 `src_aspect`）
    pub rot_scale_y: f32,
}

pub fn compute_geometry_layout(src_w: u32, src_h: u32, geom: &GeometryParams) -> GeometryLayout {
    let rot_steps = geom.rotate90 % 4;
    let swap = rot_steps % 2 == 1;
    let (rot_w, rot_h) = if swap { (src_h, src_w) } else { (src_w, src_h) };

    let crop = match geom.crop {
        Some(c) => {
            let x = c.x.clamp(0.0, 0.99);
            let y = c.y.clamp(0.0, 0.99);
            let w = c.w.clamp(0.01, 1.0 - x);
            let h = c.h.clamp(0.01, 1.0 - y);
            [x, y, w, h]
        }
        None => [0.0, 0.0, 1.0, 1.0],
    };

    let out_w = ((rot_w as f32 * crop[2]).round() as u32).max(1);
    let out_h = ((rot_h as f32 * crop[3]).round() as u32).max(1);

    let total_deg = (rot_steps as f32) * 90.0 + geom.straighten.clamp(-45.0, 45.0);
    let rad = total_deg.to_radians();
    let flip_x = if geom.flip_h { -1.0 } else { 1.0 };
    let flip_y = if geom.flip_v { -1.0 } else { 1.0 };

    GeometryLayout {
        rotated_width: rot_w,
        rotated_height: rot_h,
        output_width: out_w,
        output_height: out_h,
        crop_uv: crop,
        geom_rot: [rad.cos(), rad.sin(), flip_x, flip_y],
        src_aspect: (src_w as f32) / (src_h.max(1) as f32),
        rot_scale_y: (rot_h as f32) / (src_h.max(1) as f32),
    }
}

/// 编译 `EditParams` → 导出用 `DevelopUniforms`（单 tile 的 `uv_rect` 会在分块循环中覆写）。
pub fn build_develop_uniforms(
    params: &EditParams,
    curve_slopes: [f32; 4],
    geom: &GeometryLayout,
    source_is_hdr: bool,
    uv_rect: [f32; 4],
    dither_seed: f32,
) -> DevelopUniforms {
    let wb = compute_wb_gain_p3(
        params.wb.temperature,
        params.wb.tint,
        params.wb.gain_rgb,
    );
    let exposure_mul = params.tone.exposure.clamp(-5.0, 5.0).exp2();

    DevelopUniforms {
        film_base_mode: [
            params.film.base_rgb[0].clamp(0.02, 2.0),
            params.film.base_rgb[1].clamp(0.02, 2.0),
            params.film.base_rgb[2].clamp(0.02, 2.0),
            if params.film.mode == FilmMode::NegativeLinear {
                1.0
            } else {
                0.0
            },
        ],
        wb_and_exposure: [wb[0], wb[1], wb[2], exposure_mul],
        tone_a: [
            (params.tone.contrast / 100.0).clamp(-1.0, 1.0),
            (params.tone.highlights / 100.0).clamp(-1.0, 1.0),
            (params.tone.shadows / 100.0).clamp(-1.0, 1.0),
            (params.tone.whites / 100.0).clamp(-1.0, 1.0),
        ],
        tone_b: [
            (params.tone.blacks / 100.0).clamp(-1.0, 1.0),
            (params.color.vibrance / 100.0).clamp(-1.0, 1.0),
            (params.color.saturation / 100.0).clamp(-1.0, 1.0),
            0.46,
        ],
        hdr_ctrl: [
            if params.hdr.enabled { 1.0 } else { 0.0 },
            params.hdr.strength.clamp(0.0, 2.0),
            params.hdr.headroom.clamp(0.5, 4.0),
            if source_is_hdr { 1.0 } else { 0.0 },
        ],
        flags: [
            if params.curve.preserve_hue { 1.0 } else { 0.0 },
            0.0, // bypass_edits = false
            0.0, // show_clipping = false
            1.0, // hdr_canvas_active = true
        ],
        curve_slopes,
        uv_rect,
        geom_rot: geom.geom_rot,
        view_info: [geom.src_aspect, geom.rot_scale_y, 0.0, dither_seed],
        crop_bounds: [
            geom.crop_uv[0],
            geom.crop_uv[1],
            geom.crop_uv[0] + geom.crop_uv[2],
            geom.crop_uv[1] + geom.crop_uv[3],
        ],
        viewport_xform: [1.0, 1.0, 0.0, 0.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wb_identity_at_zero() {
        let g = compute_wb_gain_p3(0.0, 0.0, [1.0, 1.0, 1.0]);
        assert!((g[0] - 1.0).abs() < 1e-6);
        assert!((g[1] - 1.0).abs() < 1e-6);
        assert!((g[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_wb_warm_boosts_red_and_lowers_blue() {
        let warm = compute_wb_gain_p3(50.0, 0.0, [1.0, 1.0, 1.0]);
        assert!(warm[0] > 1.05 && warm[2] < 0.95);
        let cool = compute_wb_gain_p3(-50.0, 0.0, [1.0, 1.0, 1.0]);
        assert!(cool[0] < 0.95 && cool[2] > 1.05);
    }

    #[test]
    fn test_curve_lut_monotonic_and_identity() {
        let id_pts = vec![
            CurvePoint { x: 0.0, y: 0.0 },
            CurvePoint { x: 1.0, y: 1.0 },
        ];
        let (lut, slope) = sample_monotone_cubic_lut(&id_pts);
        assert!((slope - 1.0).abs() < 1e-5);
        for (i, &v) in lut.iter().enumerate() {
            let expected = i as f32 / (CURVE_LUT_SIZE - 1) as f32;
            assert!((v - expected).abs() < 1e-5);
        }

        // 极端 S 曲线也必须严格单调不减（无过冲反转）
        let s_pts = vec![
            CurvePoint { x: 0.0, y: 0.05 },
            CurvePoint { x: 0.25, y: 0.08 },
            CurvePoint { x: 0.75, y: 0.92 },
            CurvePoint { x: 1.0, y: 0.98 },
        ];
        let (s_lut, _) = sample_monotone_cubic_lut(&s_pts);
        for w in s_lut.windows(2) {
            assert!(w[1] + 1e-6 >= w[0], "curve must be monotone: {} -> {}", w[0], w[1]);
        }
    }
}
