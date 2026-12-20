//! 哈苏 / Imacon Flextight 3F (`.fff` / `.3f`) 与高精度 16-bit TIFF 解码器。
//!
//! FlexColor 产出的 `.fff` / `.3f` 本质上是扩展 TIFF 6.0 容器：
//! - 根 IFD 或次级 IFD 中保存 16-bit 原始扫描图像（正片或未反相线性负片）；
//! - 往往附带低分辨率 RGB 预览 IFD（用于资产管理器毫秒级生成缩略图）；
//! - 可能内嵌 ICC Profile（Tag 34675）与 EXIF Orientation（Tag 274）。
//!
//! 本模块统一提供：
//! 1. `decode_tiff_or_fff_high_precision`：定位最大分辨率主 IFD，无损保留 16-bit/8-bit 原始像素与 ICC；
//! 2. `decode_fff_preview_image`：缩略图专用，优先读取内嵌预览 IFD，避免为 380px 缩略图解码 400MB 主图。

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, RgbImage};
use tiff::ColorType;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

use crate::error::AppError;

/// 支持大型中画幅/大画幅 16-bit 胶片扫描（如 8000×10000×16-bit ≈ 480 MB）。
const HIGH_RES_TIFF_LIMIT_BYTES: usize = 1536 * 1024 * 1024;

#[derive(Debug)]
pub enum RawPixels {
    /// 8-bit 紧致 RGB（每像素 3 字节）
    Rgb8(Vec<u8>),
    /// 16-bit 紧致 RGB（每像素 3 × u16）
    Rgb16(Vec<u16>),
    /// 32-bit 浮点紧致 RGB（每像素 3 × f32）
    Rgb32F(Vec<f32>),
}

#[derive(Debug)]
pub struct DecodedTiffImage {
    pub width: u32,
    pub height: u32,
    pub pixels: RawPixels,
    pub orientation: Orientation,
    pub icc_profile: Option<Vec<u8>>,
    pub is_16bit: bool,
    /// 是否检测到 3F / Flextight 私有标识标签
    pub is_flextight_3f: bool,
}

fn tiff_limits() -> Limits {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = HIGH_RES_TIFF_LIMIT_BYTES;
    limits.intermediate_buffer_size = HIGH_RES_TIFF_LIMIT_BYTES;
    limits.ifd_value_size = 64 * 1024 * 1024;
    limits
}

fn parse_orientation(val: Option<u64>) -> Orientation {
    match val.unwrap_or(1) {
        1 => Orientation::NoTransforms,
        2 => Orientation::FlipHorizontal,
        3 => Orientation::Rotate180,
        4 => Orientation::FlipVertical,
        5 => Orientation::Rotate90FlipH,
        6 => Orientation::Rotate90,
        7 => Orientation::Rotate270FlipH,
        8 => Orientation::Rotate270,
        _ => Orientation::NoTransforms,
    }
}

/// 探测 IFD 中是否存在 Hasselblad / Imacon 3F 私有标签（如 0xB4C3 / 0xB4C5 / 0xC519）。
fn has_flextight_tags<R: std::io::Read + std::io::Seek>(decoder: &mut Decoder<R>) -> bool {
    const FLEX_TAGS: &[u16] = &[0xB4C3, 0xB4C5, 0xB4C7, 0xC519, 0xC51A];
    for &tag_id in FLEX_TAGS {
        if let Ok(Some(_)) = decoder.find_tag(Tag::Unknown(tag_id)) {
            return true;
        }
    }
    false
}

/// 读取当前 IFD 的 ICC Profile（Tag 34675）。
fn read_icc_profile<R: std::io::Read + std::io::Seek>(decoder: &mut Decoder<R>) -> Option<Vec<u8>> {
    decoder.get_tag_u8_vec(Tag::IccProfile).ok().filter(|v| !v.is_empty())
}

/// 读取当前 IFD 的 Orientation（Tag 274）。
fn read_orientation<R: std::io::Read + std::io::Seek>(decoder: &mut Decoder<R>) -> Orientation {
    let val = decoder
        .find_tag_unsigned::<u64>(Tag::Orientation)
        .ok()
        .flatten();
    parse_orientation(val)
}

/// 将 `tiff::DecodingResult` 统一规整为紧凑 RGB（U8 / U16 / F32），保留原始 16-bit 精度。
fn convert_decoding_result(
    result: DecodingResult,
    color_type: ColorType,
    width: u32,
    height: u32,
) -> Result<(RawPixels, bool), AppError> {
    let px_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| AppError::General("TIFF 尺寸溢出".to_string()))?;

    match result {
        DecodingResult::U16(buf) => {
            let rgb = normalize_u16_to_rgb(&buf, color_type, px_count)?;
            Ok((RawPixels::Rgb16(rgb), true))
        }
        DecodingResult::U8(buf) => {
            let rgb = normalize_u8_to_rgb(&buf, color_type, px_count)?;
            Ok((RawPixels::Rgb8(rgb), false))
        }
        DecodingResult::F32(buf) => {
            let rgb = normalize_f32_to_rgb(&buf, color_type, px_count)?;
            Ok((RawPixels::Rgb32F(rgb), true))
        }
        DecodingResult::F16(buf) => {
            let f32_buf: Vec<f32> = buf.into_iter().map(|v| v.to_f32()).collect();
            let rgb = normalize_f32_to_rgb(&f32_buf, color_type, px_count)?;
            Ok((RawPixels::Rgb32F(rgb), true))
        }
        DecodingResult::F64(buf) => {
            let f32_buf: Vec<f32> = buf.into_iter().map(|v| v as f32).collect();
            let rgb = normalize_f32_to_rgb(&f32_buf, color_type, px_count)?;
            Ok((RawPixels::Rgb32F(rgb), true))
        }
        DecodingResult::U32(buf) => {
            let u16_buf: Vec<u16> = buf.into_iter().map(|v| (v >> 16) as u16).collect();
            let rgb = normalize_u16_to_rgb(&u16_buf, color_type, px_count)?;
            Ok((RawPixels::Rgb16(rgb), true))
        }
        _ => Err(AppError::General(format!(
            "不支持的 TIFF/3F 像素存储格式: {:?}",
            color_type
        ))),
    }
}

fn normalize_u16_to_rgb(
    buf: &[u16],
    color_type: ColorType,
    px_count: usize,
) -> Result<Vec<u16>, AppError> {
    match color_type {
        ColorType::RGB(_) => {
            if buf.len() >= px_count * 3 {
                Ok(buf[..px_count * 3].to_vec())
            } else {
                Err(AppError::General("16-bit RGB 缓冲区长度不足".to_string()))
            }
        }
        ColorType::RGBA(_) => {
            if buf.len() < px_count * 4 {
                return Err(AppError::General("16-bit RGBA 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 4].chunks_exact(4) {
                let a = chunk[3] as f32 / 65535.0;
                let inv = 65535.0 * (1.0 - a);
                out.push((chunk[0] as f32 * a + inv).round().clamp(0.0, 65535.0) as u16);
                out.push((chunk[1] as f32 * a + inv).round().clamp(0.0, 65535.0) as u16);
                out.push((chunk[2] as f32 * a + inv).round().clamp(0.0, 65535.0) as u16);
            }
            Ok(out)
        }
        ColorType::Gray(_) => {
            if buf.len() < px_count {
                return Err(AppError::General("16-bit 灰度缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for &g in &buf[..px_count] {
                out.extend_from_slice(&[g, g, g]);
            }
            Ok(out)
        }
        ColorType::GrayA(_) => {
            if buf.len() < px_count * 2 {
                return Err(AppError::General("16-bit 灰度+Alpha 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 2].chunks_exact(2) {
                let a = chunk[1] as f32 / 65535.0;
                let g = (chunk[0] as f32 * a + 65535.0 * (1.0 - a))
                    .round()
                    .clamp(0.0, 65535.0) as u16;
                out.extend_from_slice(&[g, g, g]);
            }
            Ok(out)
        }
        ColorType::CMYK(_) => {
            if buf.len() < px_count * 4 {
                return Err(AppError::General("16-bit CMYK 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 4].chunks_exact(4) {
                let c = chunk[0] as f32 / 65535.0;
                let m = chunk[1] as f32 / 65535.0;
                let y = chunk[2] as f32 / 65535.0;
                let k = chunk[3] as f32 / 65535.0;
                out.push((((1.0 - c) * (1.0 - k)) * 65535.0).round().clamp(0.0, 65535.0) as u16);
                out.push((((1.0 - m) * (1.0 - k)) * 65535.0).round().clamp(0.0, 65535.0) as u16);
                out.push((((1.0 - y) * (1.0 - k)) * 65535.0).round().clamp(0.0, 65535.0) as u16);
            }
            Ok(out)
        }
        _ => Err(AppError::General(format!("不支持的 16-bit 色彩类型: {:?}", color_type))),
    }
}

fn normalize_u8_to_rgb(
    buf: &[u8],
    color_type: ColorType,
    px_count: usize,
) -> Result<Vec<u8>, AppError> {
    match color_type {
        ColorType::RGB(_) => {
            if buf.len() >= px_count * 3 {
                Ok(buf[..px_count * 3].to_vec())
            } else {
                Err(AppError::General("8-bit RGB 缓冲区长度不足".to_string()))
            }
        }
        ColorType::RGBA(_) => {
            if buf.len() < px_count * 4 {
                return Err(AppError::General("8-bit RGBA 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 4].chunks_exact(4) {
                let a = chunk[3] as f32 / 255.0;
                let inv = 255.0 * (1.0 - a);
                out.push((chunk[0] as f32 * a + inv).round().clamp(0.0, 255.0) as u8);
                out.push((chunk[1] as f32 * a + inv).round().clamp(0.0, 255.0) as u8);
                out.push((chunk[2] as f32 * a + inv).round().clamp(0.0, 255.0) as u8);
            }
            Ok(out)
        }
        ColorType::Gray(_) => {
            if buf.len() < px_count {
                return Err(AppError::General("8-bit 灰度缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for &g in &buf[..px_count] {
                out.extend_from_slice(&[g, g, g]);
            }
            Ok(out)
        }
        ColorType::GrayA(_) => {
            if buf.len() < px_count * 2 {
                return Err(AppError::General("8-bit 灰度+Alpha 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 2].chunks_exact(2) {
                let a = chunk[1] as f32 / 255.0;
                let g = (chunk[0] as f32 * a + 255.0 * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out.extend_from_slice(&[g, g, g]);
            }
            Ok(out)
        }
        ColorType::CMYK(_) => {
            if buf.len() < px_count * 4 {
                return Err(AppError::General("8-bit CMYK 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 4].chunks_exact(4) {
                let c = chunk[0] as f32 / 255.0;
                let m = chunk[1] as f32 / 255.0;
                let y = chunk[2] as f32 / 255.0;
                let k = chunk[3] as f32 / 255.0;
                out.push((((1.0 - c) * (1.0 - k)) * 255.0).round().clamp(0.0, 255.0) as u8);
                out.push((((1.0 - m) * (1.0 - k)) * 255.0).round().clamp(0.0, 255.0) as u8);
                out.push((((1.0 - y) * (1.0 - k)) * 255.0).round().clamp(0.0, 255.0) as u8);
            }
            Ok(out)
        }
        _ => Err(AppError::General(format!("不支持的 8-bit 色彩类型: {:?}", color_type))),
    }
}

fn normalize_f32_to_rgb(
    buf: &[f32],
    color_type: ColorType,
    px_count: usize,
) -> Result<Vec<f32>, AppError> {
    match color_type {
        ColorType::RGB(_) => {
            if buf.len() >= px_count * 3 {
                Ok(buf[..px_count * 3].to_vec())
            } else {
                Err(AppError::General("32-bit RGB 缓冲区长度不足".to_string()))
            }
        }
        ColorType::RGBA(_) => {
            if buf.len() < px_count * 4 {
                return Err(AppError::General("32-bit RGBA 缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for chunk in buf[..px_count * 4].chunks_exact(4) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2]]);
            }
            Ok(out)
        }
        ColorType::Gray(_) => {
            if buf.len() < px_count {
                return Err(AppError::General("32-bit 灰度缓冲区长度不足".to_string()));
            }
            let mut out = Vec::with_capacity(px_count * 3);
            for &g in &buf[..px_count] {
                out.extend_from_slice(&[g, g, g]);
            }
            Ok(out)
        }
        _ => Err(AppError::General(format!("不支持的浮点色彩类型: {:?}", color_type))),
    }
}

/// 无损高精度解码 TIFF / 3F (`.fff` / `.3f`)：
/// 遍历全部 IFD，挑选分辨率最大（且优先 16-bit）的主图 IFD，保留 16-bit 位深、ICC 与 EXIF 方向。
pub fn decode_tiff_or_fff_high_precision(path: &Path) -> Result<DecodedTiffImage, AppError> {
    let file = File::open(path)?;
    let mut decoder = Decoder::new(BufReader::new(file))
        .map_err(|e| AppError::General(format!("打开 TIFF/3F 失败: {}", e)))?
        .with_limits(tiff_limits());

    let root_orientation = read_orientation(&mut decoder);
    let root_icc = read_icc_profile(&mut decoder);
    let mut is_flex = has_flextight_tags(&mut decoder);

    let mut best_ifd = 0usize;
    let mut best_score: u64 = 0;
    let mut idx = 0usize;

    loop {
        if let (Ok((w, h)), Ok(ct)) = (decoder.dimensions(), decoder.colortype()) {
            let area = (w as u64).saturating_mul(h as u64);
            let is_hi_depth = matches!(
                ct,
                ColorType::RGB(16)
                    | ColorType::RGBA(16)
                    | ColorType::Gray(16)
                    | ColorType::GrayA(16)
                    | ColorType::CMYK(16)
                    | ColorType::RGB(32)
            );
            // 优先选最大面积；同面积优先选 16-bit
            let score = area.saturating_mul(2) + u64::from(is_hi_depth);
            if score > best_score {
                best_score = score;
                best_ifd = idx;
            }
        }
        if !is_flex && has_flextight_tags(&mut decoder) {
            is_flex = true;
        }
        if decoder.more_images() && decoder.next_image().is_ok() {
            idx += 1;
        } else {
            break;
        }
    }

    decoder
        .seek_to_image(best_ifd)
        .map_err(|e| AppError::General(format!("定位 TIFF/3F 主图 IFD 失败: {}", e)))?;

    let (width, height) = decoder
        .dimensions()
        .map_err(|e| AppError::General(format!("读取 TIFF/3F 尺寸失败: {}", e)))?;
    let color_type = decoder
        .colortype()
        .map_err(|e| AppError::General(format!("读取 TIFF/3F 色彩类型失败: {}", e)))?;

    let ifd_orientation = read_orientation(&mut decoder);
    let orientation = if ifd_orientation != Orientation::NoTransforms {
        ifd_orientation
    } else {
        root_orientation
    };
    let icc_profile = read_icc_profile(&mut decoder).or(root_icc);

    let raw = decoder
        .read_image()
        .map_err(|e| AppError::General(format!("解码 TIFF/3F 像素失败: {}", e)))?;
    let (pixels, is_16bit) = convert_decoding_result(raw, color_type, width, height)?;

    Ok(DecodedTiffImage {
        width,
        height,
        pixels,
        orientation,
        icc_profile,
        is_16bit,
        is_flextight_3f: is_flex
            || path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "fff" | "3f"))
                .unwrap_or(false),
    })
}

/// 供缩略图/网格浏览使用的快速 3F (`.fff`/`.3f`) 预览解码：
/// 1. 优先尝试提取内嵌预览 JPEG（复用 DNG/TIFF SubIFD 预览扫描器）；
/// 2. 否则在 IFD 链中挑选最接近 380–2048px 的预览 IFD；
/// 3. 最后兜底解码主图并转 8-bit。
pub fn decode_fff_preview_for_browse(
    path: &Path,
) -> Result<(DynamicImage, Orientation), AppError> {
    // 1. 先尝试从 SubIFD/预览段提取内嵌 JPEG（毫秒级，避免碰几百 MB 主图）
    if let Ok(preview) = crate::services::raw_decoders::dng_decoder::extract_best_preview(path) {
        if !preview.data.is_empty() {
            let reader = image::ImageReader::new(std::io::Cursor::new(&preview.data))
                .with_guessed_format();
            if let Ok(reader) = reader {
                if let Ok(mut dec) = reader.into_decoder() {
                    let orient = dec.orientation().unwrap_or(Orientation::NoTransforms);
                    if let Ok(img) = DynamicImage::from_decoder(dec) {
                        return Ok((img, orient));
                    }
                }
            }
        }
    }

    // 2. 在 TIFF IFD 链里找中等尺寸的预览 IFD（如 400..=2400 长边），若没有则取最小可用 IFD
    let file = File::open(path)?;
    let mut decoder = Decoder::new(BufReader::new(file))
        .map_err(|e| AppError::General(format!("打开 3F 失败: {}", e)))?
        .with_limits(tiff_limits());

    let root_orientation = read_orientation(&mut decoder);
    let mut candidates: Vec<(usize, u32, u32)> = Vec::new();
    let mut idx = 0usize;
    loop {
        if let Ok((w, h)) = decoder.dimensions() {
            if w > 0 && h > 0 {
                candidates.push((idx, w, h));
            }
        }
        if decoder.more_images() && decoder.next_image().is_ok() {
            idx += 1;
        } else {
            break;
        }
    }

    if candidates.is_empty() {
        return Err(AppError::General("3F 文件中未找到可读图像 IFD".to_string()));
    }

    // 优先选长边在 [360, 2400] 的最清晰预览；否则选面积最大者（兜底主图）
    let chosen_ifd = candidates
        .iter()
        .filter(|(_, w, h)| {
            let m = (*w).max(*h);
            (360..=2400).contains(&m)
        })
        .max_by_key(|(_, w, h)| (*w as u64) * (*h as u64))
        .or_else(|| candidates.iter().max_by_key(|(_, w, h)| (*w as u64) * (*h as u64)))
        .map(|(i, _, _)| *i)
        .unwrap_or(0);

    decoder
        .seek_to_image(chosen_ifd)
        .map_err(|e| AppError::General(format!("定位 3F 预览 IFD 失败: {}", e)))?;

    let (w, h) = decoder
        .dimensions()
        .map_err(|e| AppError::General(format!("读取 3F 预览尺寸失败: {}", e)))?;
    let ct = decoder
        .colortype()
        .map_err(|e| AppError::General(format!("读取 3F 色彩类型失败: {}", e)))?;
    let ifd_orient = read_orientation(&mut decoder);
    let orientation = if ifd_orient != Orientation::NoTransforms {
        ifd_orient
    } else {
        root_orientation
    };

    let raw = decoder
        .read_image()
        .map_err(|e| AppError::General(format!("解码 3F 预览失败: {}", e)))?;
    let (pixels, _) = convert_decoding_result(raw, ct, w, h)?;

    let rgb8 = match pixels {
        RawPixels::Rgb8(v) => v,
        RawPixels::Rgb16(v) => v.into_iter().map(|c| (c >> 8) as u8).collect(),
        RawPixels::Rgb32F(v) => v
            .into_iter()
            .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    };
    let img = RgbImage::from_raw(w, h, rgb8)
        .ok_or_else(|| AppError::General("构建 3F 预览 RGB 图像失败".to_string()))?;
    Ok((DynamicImage::ImageRgb8(img), orientation))
}

/// 快速读取 3F / TIFF 主图尺寸（不解码像素）。
pub fn read_tiff_or_fff_dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = File::open(path).ok()?;
    let mut decoder = Decoder::new(BufReader::new(file))
        .ok()?
        .with_limits(tiff_limits());
    let mut best: Option<(u32, u32)> = None;
    loop {
        if let Ok((w, h)) = decoder.dimensions() {
            let area = (w as u64) * (h as u64);
            let best_area = best.map(|(bw, bh)| (bw as u64) * (bh as u64)).unwrap_or(0);
            if area > best_area {
                best = Some((w, h));
            }
        }
        if !decoder.more_images() || decoder.next_image().is_err() {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_decode_sample_tiff_high_precision() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("000226830002.tif");
        if !path.exists() {
            return;
        }
        let decoded = decode_tiff_or_fff_high_precision(&path).expect("sample tif should decode");
        assert!(decoded.width > 0 && decoded.height > 0);
    }

    #[test]
    fn test_decode_synthetic_16bit_fff() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_output")
            .join(format!("fff_16bit_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fff_path = dir.join("scan_test.fff");

        // 构造一个 16-bit RGB TIFF 保存为 .fff 验证无损 16-bit 读取
        let width = 16u32;
        let height = 8u32;
        let mut raw_u16 = Vec::with_capacity((width * height * 3) as usize);
        for i in 0..(width * height) {
            raw_u16.push(((i * 511) % 65535) as u16);
            raw_u16.push(((i * 331) % 65535) as u16);
            raw_u16.push(((i * 197) % 65535) as u16);
        }
        {
            let file = File::create(&fff_path).unwrap();
            let mut enc = tiff::encoder::TiffEncoder::new(file).unwrap();
            enc.write_image::<tiff::encoder::colortype::RGB16>(width, height, &raw_u16)
                .unwrap();
        }

        let decoded = decode_tiff_or_fff_high_precision(&fff_path).expect("16-bit fff should decode");
        assert_eq!(decoded.width, width);
        assert_eq!(decoded.height, height);
        assert!(decoded.is_16bit);
        assert!(decoded.is_flextight_3f);
        match decoded.pixels {
            RawPixels::Rgb16(px) => assert_eq!(px, raw_u16),
            _ => panic!("expected Rgb16"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
