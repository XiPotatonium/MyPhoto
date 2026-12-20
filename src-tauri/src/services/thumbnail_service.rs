use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::Arc;

use fast_image_resize::images::Image as FirImage;
use fast_image_resize::{FilterType as FirFilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageReader, RgbImage};

use crate::error::AppError;
use crate::services::image_cache::{
    PhotoCacheKey, ThumbCacheKey, photo_preview_cache, thumbnail_cache,
};

pub const DEFAULT_THUMBNAIL_SIZE: u32 = 380;
const THUMB_JPEG_QUALITY: u8 = 82;
const PHOTO_PREVIEW_JPEG_QUALITY: u8 = 92;

/// 解码图像并返回 `(未旋转的 DynamicImage, EXIF Orientation)`。
/// 缩略图路径先缩放到目标边长后再旋转，避免对 40MP 原图做全像素转置拷贝（提速并省内存）。
fn decode_with_orientation_from_bytes(
    image_bytes: &[u8],
) -> Result<(DynamicImage, Orientation), AppError> {
    let reader = ImageReader::new(Cursor::new(image_bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder)?;
    Ok((img, orientation))
}

fn decode_standard_file_with_orientation(
    file_path: &Path,
) -> Result<(DynamicImage, Orientation), AppError> {
    let file = File::open(file_path)?;
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder)?;
    Ok((img, orientation))
}

fn load_image_with_orientation(file_path: &Path) -> Result<(DynamicImage, Orientation), AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "tif" | "tiff" | "bmp" => {
            decode_standard_file_with_orientation(file_path)
        }
        "raf" => {
            let jpeg_data = crate::services::raw_decoders::raf_decoder::extract_embedded_jpeg(
                file_path,
            )
            .map_err(|e| AppError::General(format!("Failed to decode RAF: {}", e)))?;
            decode_with_orientation_from_bytes(&jpeg_data)
        }
        "dng" => {
            let preview = crate::services::raw_decoders::dng_decoder::extract_best_preview(
                file_path,
            )
            .map_err(|e| AppError::General(format!("Failed to decode DNG: {}", e)))?;
            if preview.data.is_empty() {
                return decode_standard_file_with_orientation(file_path);
            }
            decode_with_orientation_from_bytes(&preview.data)
        }
        "fff" | "3f" => {
            crate::services::raw_decoders::fff_decoder::decode_fff_preview_for_browse(file_path)
        }
        _ => Err(AppError::General(format!("Unsupported format: {}", ext))),
    }
}

/// 计算等比放入 `max_size × max_size` 框内的目标宽高（不放大原图）。
fn fit_dimensions(src_w: u32, src_h: u32, max_size: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1, 1);
    }
    let max_dim = src_w.max(src_h);
    if max_dim <= max_size {
        return (src_w, src_h);
    }
    let scale = max_size as f64 / max_dim as f64;
    let dst_w = ((src_w as f64 * scale).round() as u32).max(1);
    let dst_h = ((src_h as f64 * scale).round() as u32).max(1);
    (dst_w, dst_h)
}

/// 使用 `fast_image_resize` SIMD 引擎将图像快速缩放到目标尺寸。
fn simd_resize_rgb8(img: DynamicImage, max_size: u32) -> Result<DynamicImage, AppError> {
    let rgb = img.into_rgb8();
    let (src_w, src_h) = rgb.dimensions();
    let (dst_w, dst_h) = fit_dimensions(src_w, src_h, max_size);

    if dst_w == src_w && dst_h == src_h {
        return Ok(DynamicImage::ImageRgb8(rgb));
    }

    let src_view = FirImage::from_vec_u8(src_w, src_h, rgb.into_raw(), PixelType::U8x3)
        .map_err(|e| AppError::General(format!("fast_image_resize src error: {}", e)))?;
    let mut dst_view = FirImage::new(dst_w, dst_h, PixelType::U8x3);

    let mut resizer = Resizer::new();
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FirFilterType::Bilinear));
    resizer
        .resize(&src_view, &mut dst_view, &options)
        .map_err(|e| AppError::General(format!("fast_image_resize error: {}", e)))?;

    let resized = RgbImage::from_raw(dst_w, dst_h, dst_view.into_vec())
        .ok_or_else(|| AppError::General("Failed to construct resized RGB image".into()))?;
    Ok(DynamicImage::ImageRgb8(resized))
}

fn encode_rgb_jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>, AppError> {
    let mut buf = Vec::with_capacity(32 * 1024);
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality);
    encoder.encode(
        img.as_raw(),
        img.width(),
        img.height(),
        ExtendedColorType::Rgb8,
    )?;
    Ok(buf)
}

/// 生成或从二级缓存（RAM + 磁盘）读取缩略图 JPEG 字节。
pub async fn generate_thumbnail_bytes(
    file_path: &Path,
    max_size: u32,
) -> Result<Arc<Vec<u8>>, AppError> {
    let size = max_size.clamp(120, 520);
    let path_buf = file_path.to_path_buf();
    let key = tokio::task::spawn_blocking({
        let p = path_buf.clone();
        move || ThumbCacheKey::from_file(&p, size)
    })
    .await
    .map_err(|e| AppError::General(format!("stat task failed: {}", e)))??;

    thumbnail_cache()
        .get_or_generate(key, move || {
            let (img, orientation) = load_image_with_orientation(&path_buf)?;
            // 先 SIMD 缩放到小尺寸，再对小图做 EXIF 方向旋转（比先旋原图快两个数量级）
            let mut thumb = simd_resize_rgb8(img, size)?;
            thumb.apply_orientation(orientation);
            let rgb = thumb.into_rgb8();
            encode_rgb_jpeg(&rgb, THUMB_JPEG_QUALITY)
        })
        .await
}

/// 读取大图显示字节及 MIME 类型：
/// - JPG/JPEG/PNG：直接异步读取原始文件字节（零重编码，保留 Ultra HDR Gain Map 与 ICC）
/// - RAF/DNG/TIF/BMP：按需解码并经由 `PhotoPreviewCache` 缓存 JPEG 字节
pub async fn read_photo_bytes(file_path: &Path) -> Result<(Arc<Vec<u8>>, &'static str), AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "jpg" | "jpeg" => {
            let bytes = tokio::fs::read(file_path).await?;
            Ok((Arc::new(bytes), "image/jpeg"))
        }
        "png" => {
            let bytes = tokio::fs::read(file_path).await?;
            Ok((Arc::new(bytes), "image/png"))
        }
        _ => {
            let path_buf = file_path.to_path_buf();
            let key = tokio::task::spawn_blocking({
                let p = path_buf.clone();
                move || PhotoCacheKey::from_file(&p)
            })
            .await
            .map_err(|e| AppError::General(format!("stat task failed: {}", e)))??;

            let bytes = photo_preview_cache()
                .get_or_generate(key, move || {
                    let (mut img, orientation) = load_image_with_orientation(&path_buf)?;
                    img.apply_orientation(orientation);
                    let rgb = img.into_rgb8();
                    encode_rgb_jpeg(&rgb, PHOTO_PREVIEW_JPEG_QUALITY)
                })
                .await?;
            Ok((bytes, "image/jpeg"))
        }
    }
}
