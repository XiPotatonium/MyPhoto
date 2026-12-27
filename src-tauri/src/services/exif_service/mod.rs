mod common;
pub(crate) mod jpg;
pub(crate) mod raf;
pub(crate) mod tiff;
pub(crate) mod dng;
pub(crate) mod bmp;

use std::path::Path;

use rayon::prelude::*;

use crate::models::exif::{ExifInfo, ExifWriteRequest};

// ── read ──────────────────────────────────────────────────────────────────────

/// 一次读取图片的 EXIF 信息与 Ultra HDR 标记（JPEG 单次文件打开完成 EXIF + HDR + 尺寸）。
pub fn read_metadata(file_path: &Path) -> Result<(ExifInfo, bool), crate::error::AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase());

    let (mut info, is_hdr) = match ext.as_deref() {
        Some("jpg") | Some("jpeg") => {
            let (exif_opt, hdr, sof_dims) = common::read_jpeg_header_metadata(file_path)?;
            let mut info = exif_opt.unwrap_or_default();
            if info.image_width.is_none() || info.image_height.is_none() {
                if let Some((w, h)) = sof_dims {
                    info.image_width = Some(w);
                    info.image_height = Some(h);
                }
            }
            (info, hdr)
        }
        Some("raf") => match raf::read_exif_raf(file_path) {
            Ok(info) => (info, false),
            Err(crate::error::AppError::Exif(_)) => (ExifInfo::default(), false),
            Err(e) => return Err(e),
        },
        Some("dng") => match dng::read_exif_dng(file_path) {
            Ok(info) => (info, false),
            Err(crate::error::AppError::Exif(_)) => (ExifInfo::default(), false),
            Err(e) => return Err(e),
        },
        Some("tif") | Some("tiff") | Some("fff") | Some("3f") => match tiff::read_exif_tiff(file_path) {
            Ok(info) => (info, false),
            Err(crate::error::AppError::Exif(_)) => (ExifInfo::default(), false),
            Err(e) => return Err(e),
        },
        Some("bmp") => (bmp::read_exif_bmp(file_path)?, false),
        _ => match jpg::read_exif_jpg(file_path) {
            Ok(info) => (info, false),
            Err(crate::error::AppError::Exif(_)) => (ExifInfo::default(), false),
            Err(e) => return Err(e),
        },
    };

    if info.image_width.is_none() || info.image_height.is_none() {
        if let Some((width, height)) = read_image_dimensions(file_path, ext.as_deref()) {
            info.image_width = Some(width);
            info.image_height = Some(height);
        }
    }

    // Populate file creation time from filesystem metadata
    if let Ok(metadata) = std::fs::metadata(file_path) {
        if let Ok(created) = metadata.created() {
            let datetime = chrono::DateTime::<chrono::Local>::from(created);
            info.file_created_time = Some(datetime.format("%Y-%m-%d %H:%M:%S").to_string());
        }
    }

    Ok((info, is_hdr))
}

/// Read EXIF info from any supported image file.
pub fn read_exif(file_path: &Path) -> Result<ExifInfo, crate::error::AppError> {
    read_metadata(file_path).map(|(info, _)| info)
}

/// 轻量只读 EXIF 头部（专为递归焦段统计优化）：
/// 跳过像素尺寸解码兜底与文件元数据 syscall，BMP 直接返回空 EXIF。
pub fn read_exif_for_stats(file_path: &Path) -> Result<ExifInfo, crate::error::AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    match ext.as_deref() {
        Some("jpg") | Some("jpeg") => {
            let (exif_opt, _, _) = common::read_jpeg_header_metadata(file_path)?;
            Ok(exif_opt.unwrap_or_default())
        }
        Some("raf") => match raf::read_exif_raf(file_path) {
            Ok(info) => Ok(info),
            Err(crate::error::AppError::Exif(_)) => Ok(ExifInfo::default()),
            Err(e) => Err(e),
        },
        Some("dng") => match dng::read_exif_dng(file_path) {
            Ok(info) => Ok(info),
            Err(crate::error::AppError::Exif(_)) => Ok(ExifInfo::default()),
            Err(e) => Err(e),
        },
        Some("tif") | Some("tiff") | Some("fff") | Some("3f") => match tiff::read_exif_tiff(file_path) {
            Ok(info) => Ok(info),
            Err(crate::error::AppError::Exif(_)) => Ok(ExifInfo::default()),
            Err(e) => Err(e),
        },
        Some("bmp") => Ok(ExifInfo::default()),
        _ => match jpg::read_exif_jpg(file_path) {
            Ok(info) => Ok(info),
            Err(crate::error::AppError::Exif(_)) => Ok(ExifInfo::default()),
            Err(e) => Err(e),
        },
    }
}

/// 从图像文件本身读取像素尺寸（仅解析文件头，不解码像素数据）。
/// 作为 EXIF 中缺少尺寸标签时的兜底来源。
fn read_image_dimensions(file_path: &Path, ext: Option<&str>) -> Option<(u32, u32)> {
    use std::io::Cursor;

    match ext {
        // RAF：单句柄读取内嵌 JPEG 前缀从头部解析尺寸
        Some("raf") => {
            const RAF_PREFIX_LEN: usize = 512 * 1024;
            let jpeg_data = crate::services::raw_decoders::raf_decoder::extract_embedded_jpeg_prefix(
                file_path,
                RAF_PREFIX_LEN,
            )
            .ok()?;
            let reader = image::ImageReader::new(Cursor::new(&jpeg_data))
                .with_guessed_format()
                .ok()?;
            reader.into_dimensions().ok()
        }
        // DNG：单句柄从 IFD 链读预览尺寸或前缀
        Some("dng") => {
            const DNG_PREFIX_LEN: usize = 512 * 1024;
            let prefixes = crate::services::raw_decoders::dng_decoder::extract_preview_prefixes(
                file_path,
                DNG_PREFIX_LEN,
            )
            .ok()?;
            for preview in prefixes {
                if preview.width > 0 && preview.height > 0 {
                    return Some((preview.width, preview.height));
                }
                if !preview.data.is_empty() {
                    if let Ok(reader) = image::ImageReader::new(Cursor::new(&preview.data))
                        .with_guessed_format()
                    {
                        if let Ok(dims) = reader.into_dimensions() {
                            return Some(dims);
                        }
                    }
                }
            }
            None
        }
        Some("fff") | Some("3f") => {
            crate::services::raw_decoders::fff_decoder::read_tiff_or_fff_dimensions(file_path)
        }
        // 标准格式（JPG/PNG/TIFF/BMP 等）：image crate 直接读取文件头
        _ => {
            let reader = image::ImageReader::open(file_path)
                .ok()?
                .with_guessed_format()
                .ok()?;
            reader.into_dimensions().ok()
        }
    }
}

// ── EXIF → JPEG APP1 payload ─────────────────────────────────────────────────

/// 将 `ExifInfo` 中的常用字段序列化为 JPEG APP1 所需的 EXIF 负载
/// （包含 `Exif\0\0` 前缀，可直接作为 APP1 段内容写入）。
///
/// 用于 TIF/BMP → HDR JPG 转换时保留评级、拍摄参数等元数据：
/// 转换后的 JPG 会成为图片组的 jpgPath，若不复制 EXIF，照片信息面板会变空。
/// 字段无法序列化或负载超过 APP1 上限时返回 `None`，不影响图像转换本身。
pub fn build_exif_app1_payload(info: &ExifInfo) -> Option<Vec<u8>> {
    let request = ExifWriteRequest {
        datetime: info.datetime.clone().filter(|s| !s.trim().is_empty()),
        camera_make: info.camera_make.clone().filter(|s| !s.trim().is_empty()),
        camera_model: info.camera_model.clone().filter(|s| !s.trim().is_empty()),
        lens_model: info.lens_model.clone().filter(|s| !s.trim().is_empty()),
        focal_length: info.focal_length,
        focal_length_35mm: info.focal_length_35mm,
        focal_length_crop_factor: None,
        film_format: info.film_format.clone().filter(|s| !s.trim().is_empty()),
        film_stock: info.film_stock.clone().filter(|s| !s.trim().is_empty()),
        shutter_speed: info.shutter_speed.clone().filter(|s| !s.trim().is_empty()),
        aperture: info.aperture,
        iso: info.iso,
        gps_latitude: info.gps_latitude,
        gps_longitude: info.gps_longitude,
        rating: info.rating.filter(|r| *r <= 5),
    };

    let (tags, fields) = match common::build_exif_changes(&request) {
        Ok(result) => result,
        Err(_) => {
            // 个别字段（例如非标准快门字符串）无法解析时，丢弃快门后重试。
            let mut fallback = request.clone();
            fallback.shutter_speed = None;
            common::build_exif_changes(&fallback).ok()?
        }
    };
    if tags.is_empty() {
        return None;
    }

    let tiff = common::build_merged_exif_bytes(&[], &tags, &fields).ok()?;
    let mut payload = Vec::with_capacity(6 + tiff.len());
    payload.extend_from_slice(b"Exif\0\0");
    payload.extend_from_slice(&tiff);
    // APP1 长度字段为 u16（含长度自身的 2 字节）。
    if payload.len() > 0xFFFF - 2 {
        return None;
    }
    Some(payload)
}

// ── write EXIF fields ─────────────────────────────────────────────────────────

/// Write EXIF fields to one or more image files in parallel.
///
/// Only fields with `Some` value in `req` are written; the rest are preserved.
/// When multiple file paths are provided, they are processed concurrently using
/// a thread pool sized to the number of available CPU cores.
///
/// Supported formats: JPEG, RAF, DNG, TIFF.
/// BMP format does not support EXIF and will return an error.
pub fn write_exif_fields(
    file_paths: &[String],
    req: &ExifWriteRequest,
) -> Result<(), crate::error::AppError> {
    // Separate paths by format type
    let mut jpg_paths: Vec<&String> = Vec::new();
    let mut raf_paths: Vec<&String> = Vec::new();
    let mut tiff_paths: Vec<&String> = Vec::new();
    let mut dng_paths: Vec<&String> = Vec::new();
    let mut unsupported_write_paths: Vec<&String> = Vec::new();

    for p in file_paths {
        let ext = Path::new(p)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase());
        match ext.as_deref() {
            Some("raf") => raf_paths.push(p),
            Some("tif") | Some("tiff") => tiff_paths.push(p),
            Some("dng") => dng_paths.push(p),
            Some("bmp") | Some("fff") | Some("3f") => unsupported_write_paths.push(p),
            _ => jpg_paths.push(p),
        }
    }

    // BMP does not support EXIF write
    if !unsupported_write_paths.is_empty() {
        return Err(crate::error::AppError::General(format!(
            "EXIF write not supported for BMP format: {}",
            unsupported_write_paths.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        )));
    }

    // Process RAF files
    for raf_path in &raf_paths {
        let path = Path::new(raf_path.as_str());
        raf::write_exif_fields_raf(path, req)?;
    }

    // Process TIFF files
    for tiff_path in &tiff_paths {
        let path = Path::new(tiff_path.as_str());
        tiff::write_exif_fields_tiff(path, req)?;
    }

    // Process DNG files
    for dng_path in &dng_paths {
        let path = Path::new(dng_path.as_str());
        dng::write_exif_fields_dng(path, req)?;
    }

    if jpg_paths.is_empty() {
        return Ok(());
    }

    if jpg_paths.len() == 1 {
        let path = Path::new(jpg_paths[0].as_str());
        return jpg::write_exif_fields_jpg(path, req);
    }

    let errors: Vec<String> = jpg_paths
        .par_iter()
        .filter_map(|file_path_str| {
            let path = Path::new(file_path_str.as_str());
            jpg::write_exif_fields_jpg(path, req)
                .err()
                .map(|e| format!("{}: {}", file_path_str, e))
        })
        .collect();

    if !errors.is_empty() {
        return Err(crate::error::AppError::General(format!(
            "Failed to write EXIF to {} file(s): {}",
            errors.len(),
            errors.join("; ")
        )));
    }

    Ok(())
}

// ── Tests ───────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_read_exif_dimensions_fallback_without_exif() {
        // 生成一张不含 EXIF 的 PNG，验证尺寸从图像文件头兜底读取
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_output");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("no_exif_dims.png");
        image::DynamicImage::new_rgb8(320, 240).save(&path).unwrap();

        let info = read_exif(&path).expect("read_exif should not fail for file without EXIF");
        assert_eq!(info.image_width, Some(320));
        assert_eq!(info.image_height, Some(240));
    }

    #[test]
    fn test_read_exif_dimensions_from_raf_fallback_helper() {
        // RAF 内嵌 JPEG 尺寸可通过兜底函数直接读取
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("sample.RAF");
        let dims = read_image_dimensions(&path, Some("raf"));
        assert!(dims.is_some(), "RAF dimensions fallback should succeed");
        let (w, h) = dims.unwrap();
        assert!(w > 0 && h > 0, "Dimensions should be positive: {}x{}", w, h);
    }

    /// 回归测试：同一 base name 的 TIF 与 JPG 并发写 EXIF 时，
    /// 两边都必须保留自己的内容。
    ///
    /// 历史上 `common::atomic_write` 用 `stem.tmp` 作临时文件，
    /// `X.TIF` 与 `X.jpg` 会共用 `X.tmp`：批量写时并发跑，就会把 TIFF 内容
    /// 写进 .jpg，同时让 .TIF 的 rename 报“找不到文件”。
    #[test]
    fn test_concurrent_write_same_stem_tiff_and_jpg_keeps_own_content() {
        use std::io::Read;
        use std::path::Path;

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let data_dir = root.join("test_data");
        let dir = root
            .join("test_output")
            .join(format!("same_stem_race_{}", std::process::id()));

        let file_head = |path: &Path| -> Vec<u8> {
            let mut file = std::fs::File::open(path).expect("open for head");
            let mut head = [0u8; 2];
            file.read_exact(&mut head).expect("read head");
            head.to_vec()
        };

        for round in 0..3 {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();

            let tif_path = dir.join("1234.TIF");
            let jpg_path = dir.join("1234.jpg");
            std::fs::copy(data_dir.join("000226830002.tif"), &tif_path).unwrap();
            std::fs::copy(data_dir.join("sample.jpg"), &jpg_path).unwrap();

            let tif_req = ExifWriteRequest {
                camera_model: Some("ONLY-TIFF".to_string()),
                ..Default::default()
            };
            let jpg_req = ExifWriteRequest {
                camera_model: Some("ONLY-JPEG".to_string()),
                ..Default::default()
            };

            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let _ = tiff::write_exif_fields_tiff(&tif_path, &tif_req);
                });
                scope.spawn(|| {
                    let _ = jpg::write_exif_fields_jpg(&jpg_path, &jpg_req);
                });
            });

            assert_eq!(
                file_head(&tif_path),
                b"II".to_vec(),
                "round {round}: .TIF 里出现了 JPEG 内容（临时文件重名冲突）"
            );
            assert_eq!(
                file_head(&jpg_path),
                vec![0xFF, 0xD8],
                "round {round}: .jpg 里出现了 TIFF 内容（临时文件重名冲突）"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 回归测试：向 Ultra HDR JPEG 写入评分/相机信息后，MPF 的主图大小与增益图偏移
    /// 必须随之更新，确保第二张增益图仍可定位且 HDR 标记不丢失。
    #[test]
    fn test_write_exif_preserves_ultra_hdr_mpf() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_output")
            .join(format!("hdr_exif_preserve_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src_tif = dir.join("scene.tif");
        let mut img = image::RgbImage::new(32, 24);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgb([((x * 8).min(255)) as u8, ((y * 10).min(255)) as u8, 200]);
        }
        img.save_with_format(&src_tif, image::ImageFormat::Tiff).unwrap();

        let outcome = crate::services::hdr_service::convert_file_to_hdr(&src_tif, None)
            .expect("convert_file_to_hdr should succeed");
        let hdr_jpg = outcome.output_path;

        // 写入较长的 EXIF 字段，强制改变 APP1 长度
        let req = ExifWriteRequest {
            rating: Some(5),
            camera_make: Some("FUJIFILM".to_string()),
            camera_model: Some("X-T5 Ultra HDR Preservation Test".to_string()),
            lens_model: Some("XF 35mm F1.4 R".to_string()),
            ..Default::default()
        };
        jpg::write_exif_fields_jpg(&hdr_jpg, &req).expect("writing EXIF to HDR jpg should succeed");

        // 1. 单次元数据扫描应同时读到新 EXIF 和 is_hdr == true
        let (info, is_hdr) = read_metadata(&hdr_jpg).expect("read_metadata should succeed");
        assert!(is_hdr, "Ultra HDR flag must remain true after EXIF write");
        assert_eq!(info.rating, Some(5));
        assert_eq!(info.camera_make.as_deref(), Some("FUJIFILM"));
        assert_eq!(
            info.camera_model.as_deref(),
            Some("X-T5 Ultra HDR Preservation Test")
        );

        // 2. 验证 MPF 中的主图大小与附加增益图起点仍精确指向第二张 JPEG SOI (FF D8)
        let bytes = std::fs::read(&hdr_jpg).unwrap();
        let mut pos = 2usize;
        let mut mpf_start = None;
        while pos + 4 <= bytes.len() && bytes[pos] == 0xFF {
            let marker = bytes[pos + 1];
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            if marker == 0xE2 && pos + 8 <= bytes.len() && &bytes[pos + 4..pos + 8] == b"MPF\0" {
                mpf_start = Some(pos);
                break;
            }
            pos += 2 + len;
        }
        let mpf_start = mpf_start.expect("MPF segment must exist");
        let tiff = mpf_start + 8;
        let primary_size = u32::from_le_bytes(bytes[tiff + 54..tiff + 58].try_into().unwrap()) as usize;
        let secondary_size = u32::from_le_bytes(bytes[tiff + 70..tiff + 74].try_into().unwrap()) as usize;
        let secondary_offset = u32::from_le_bytes(bytes[tiff + 74..tiff + 78].try_into().unwrap()) as usize;

        let secondary_start = tiff + secondary_offset;
        assert_eq!(primary_size, secondary_start, "MPF primary_size must equal secondary_start");
        assert_eq!(secondary_start + secondary_size, bytes.len(), "secondary image must end at EOF");
        assert_eq!(&bytes[secondary_start..secondary_start + 2], &[0xFF, 0xD8], "secondary_start must point to JPEG SOI");

        // 增益图仍可正常解码
        let gain = image::load_from_memory(&bytes[secondary_start..]).expect("gain map JPEG must decode");
        assert_eq!(gain.width(), 32);
        assert_eq!(gain.height(), 24);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_write_and_read_focal_length_35mm_across_formats() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let data_dir = root.join("test_data");
        let dir = root
            .join("test_output")
            .join(format!("fl35_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let req = ExifWriteRequest {
            focal_length: Some(80.0),
            focal_length_35mm: Some(44),
            film_format: Some("6x6".to_string()),
            film_stock: Some("Kodak Portra 400".to_string()),
            ..Default::default()
        };

        for (src_name, dst_name) in [
            ("sample.jpg", "fl35.jpg"),
            ("000226830002.tif", "fl35.tif"),
            ("sample.RAF", "fl35.RAF"),
            ("DSCF0409.dng", "fl35.dng"),
        ] {
            let dst = dir.join(dst_name);
            std::fs::copy(data_dir.join(src_name), &dst).unwrap();
            let dst_str = dst.to_string_lossy().to_string();
            write_exif_fields(&[dst_str.clone()], &req).expect("write focal_length_35mm should succeed");

            let info = read_exif_for_stats(&dst).expect("read_exif_for_stats should succeed");
            assert_eq!(
                info.focal_length_35mm,
                Some(44),
                "{dst_name} should read back focal_length_35mm = 44"
            );
            assert!(
                info.focal_length.map_or(false, |v| (v - 80.0).abs() < 0.2),
                "{dst_name} should read back focal_length ≈ 80.0, got {:?}",
                info.focal_length
            );
            assert_eq!(
                info.film_format.as_deref(),
                Some("6x6"),
                "{dst_name} should read back film_format = 6x6"
            );
            assert_eq!(
                info.film_stock.as_deref(),
                Some("Kodak Portra 400"),
                "{dst_name} should read back film_stock = Kodak Portra 400"
            );

            // 验证中文胶卷名写入 & 仅更新胶卷时保留已有画幅
            let zh_req = ExifWriteRequest {
                film_stock: Some("乐凯 Lucky SHD 100".to_string()),
                ..Default::default()
            };
            write_exif_fields(&[dst_str], &zh_req).expect("write Chinese film_stock should succeed");
            let info2 = read_exif_for_stats(&dst).expect("re-read should succeed");
            assert_eq!(
                info2.film_format.as_deref(),
                Some("6x6"),
                "{dst_name} should preserve existing film_format when only updating film_stock"
            );
            assert_eq!(
                info2.film_stock.as_deref(),
                Some("乐凯 Lucky SHD 100"),
                "{dst_name} should read back Chinese film_stock"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
