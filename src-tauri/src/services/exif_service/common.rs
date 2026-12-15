use std::io::Cursor;
use std::path::Path;

use exif::experimental::Writer as ExifWriter;
use exif::{Context, Field, In, Rational, Tag, Value};

use crate::models::exif::{ExifInfo, ExifWriteRequest};

// ── Atomic Write Helper ──────────────────────────────────────────────────────

/// Write data to a file atomically by first writing to a temporary file
/// in the same directory, then renaming it over the target path.
/// This prevents file corruption if the process is interrupted mid-write.
///
/// 临时文件名必须**唯一**：批量写 EXIF 时，同一个 base name 的 TIF 与其同名 JPG
/// 会被同时提交（`48370003.TIF` 与 `48370003.jpg`），并发执行时若沿用
/// `stem.tmp`，两条写入会共用同一个临时文件，后写的一方会把前一方的内容覆盖掉，
/// 再被对方 rename 走，结果就是把 TIFF 内容写进了 .jpg，并让另一方 rename
/// 报“找不到文件”。用 pid + 进程内自增序号保证每个写入者独占自己的临时文件。
pub fn atomic_write(file_path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp_path = exif_temp_path(file_path);

    if let Err(error) = std::fs::write(&tmp_path, data) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&tmp_path, file_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error);
    }
    Ok(())
}

/// 为一次写入分配独占的临时文件路径（与目标同目录，便于原子 rename）。
///
/// 用 pid + 进程内自增序号：同一目录下 `X.TIF` 与 `X.jpg` 会同时写，
/// 若沿用 `stem.tmp` 两者就共用同一个临时文件（见 `atomic_write` 的说明）。
fn exif_temp_path(file_path: &Path) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    file_path.with_extension(format!(
        "myphoto-{}-{}.tmp",
        std::process::id(),
        sequence
    ))
}

// ── EXIF Read Helpers ─────────────────────────────────────────────────────────

/// Extract a text string from an EXIF field, properly handling UTF-8 encoded text.
///
/// The `exif` crate's `display_value()` escapes non-ASCII bytes (e.g. Chinese characters
/// become `\xe5\xb8\x83...`). This function reads the raw bytes and decodes them as UTF-8
/// to correctly handle multi-byte characters.
fn field_to_string(field: &exif::Field) -> Option<String> {
    match &field.value {
        exif::Value::Ascii(vec) => {
            for s in vec {
                let decoded = String::from_utf8_lossy(s).trim().to_string();
                if !decoded.is_empty() {
                    return Some(decoded);
                }
            }
            None
        }
        _ => {
            let s = field.display_value().to_string().trim_matches('"').trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        }
    }
}

/// Extract [`ExifInfo`] from already-parsed EXIF data.
/// Shared by all format-specific readers.
pub(super) fn parse_exif_data(exif_data: &exif::Exif) -> Result<ExifInfo, crate::error::AppError> {
    let mut info = ExifInfo::default();

    // DateTime
    if let Some(field) = exif_data.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY) {
        info.datetime = field_to_string(field);
    } else if let Some(field) = exif_data.get_field(exif::Tag::DateTime, exif::In::PRIMARY) {
        info.datetime = field_to_string(field);
    }

    // GPS
    if let (Some(lat), Some(lat_ref), Some(lon), Some(lon_ref)) = (
        exif_data.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY),
        exif_data.get_field(exif::Tag::GPSLatitudeRef, exif::In::PRIMARY),
        exif_data.get_field(exif::Tag::GPSLongitude, exif::In::PRIMARY),
        exif_data.get_field(exif::Tag::GPSLongitudeRef, exif::In::PRIMARY),
    ) {
        if let (Some(lat_val), Some(lon_val)) = (
            parse_gps_rational(&lat.value),
            parse_gps_rational(&lon.value),
        ) {
            let lat_sign = if lat_ref.display_value().to_string().contains('S') { -1.0 } else { 1.0 };
            let lon_sign = if lon_ref.display_value().to_string().contains('W') { -1.0 } else { 1.0 };
            info.gps_latitude = Some(lat_val * lat_sign);
            info.gps_longitude = Some(lon_val * lon_sign);
        }
    }

    // Camera Make
    if let Some(field) = exif_data.get_field(exif::Tag::Make, exif::In::PRIMARY) {
        info.camera_make = field_to_string(field);
    }

    // Camera Model
    if let Some(field) = exif_data.get_field(exif::Tag::Model, exif::In::PRIMARY) {
        info.camera_model = field_to_string(field);
    }

    // Lens Model & Make
    let lens_make = exif_data
        .get_field(exif::Tag::LensMake, exif::In::PRIMARY)
        .and_then(|f| field_to_string(f));
    let lens_model = exif_data
        .get_field(exif::Tag::LensModel, exif::In::PRIMARY)
        .and_then(|f| field_to_string(f));
    info.lens_model = match (lens_make, lens_model) {
        (Some(make), Some(model)) => Some(format!("{}: {}", make, model)),
        (None, Some(model)) => Some(model),
        (Some(make), None) => Some(make),
        (None, None) => None,
    };

    // Focal Length
    if let Some(field) = exif_data.get_field(exif::Tag::FocalLength, exif::In::PRIMARY) {
        if let exif::Value::Rational(ref v) = field.value {
            if let Some(r) = v.first() {
                info.focal_length = Some(r.to_f64() as f32);
            }
        }
    }

    // Shutter Speed (ExposureTime)
    if let Some(field) = exif_data.get_field(exif::Tag::ExposureTime, exif::In::PRIMARY) {
        info.shutter_speed = Some(field.display_value().to_string());
    }

    // Aperture (FNumber)
    if let Some(field) = exif_data.get_field(exif::Tag::FNumber, exif::In::PRIMARY) {
        if let exif::Value::Rational(ref v) = field.value {
            if let Some(r) = v.first() {
                info.aperture = Some(r.to_f64() as f32);
            }
        }
    }

    // ISO
    if let Some(field) = exif_data.get_field(exif::Tag::PhotographicSensitivity, exif::In::PRIMARY) {
        if let exif::Value::Short(ref v) = field.value {
            if let Some(&val) = v.first() {
                info.iso = Some(val as u32);
            }
        } else if let exif::Value::Long(ref v) = field.value {
            if let Some(&val) = v.first() {
                info.iso = Some(val);
            }
        }
    }

    // Image dimensions
    if let Some(field) = exif_data.get_field(exif::Tag::PixelXDimension, exif::In::PRIMARY) {
        if let exif::Value::Long(ref v) = field.value {
            info.image_width = v.first().copied();
        } else if let exif::Value::Short(ref v) = field.value {
            info.image_width = v.first().map(|&x| x as u32);
        }
    }
    if let Some(field) = exif_data.get_field(exif::Tag::PixelYDimension, exif::In::PRIMARY) {
        if let exif::Value::Long(ref v) = field.value {
            info.image_height = v.first().copied();
        } else if let exif::Value::Short(ref v) = field.value {
            info.image_height = v.first().map(|&x| x as u32);
        }
    }

    // Orientation
    if let Some(field) = exif_data.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
        if let exif::Value::Short(ref v) = field.value {
            info.orientation = v.first().copied();
        }
    }

    // Rating (XMP Rating tag - 0x4746)
    if let Some(field) = exif_data.get_field(exif::Tag(exif::Context::Tiff, 0x4746), exif::In::PRIMARY) {
        if let exif::Value::Short(ref v) = field.value {
            if let Some(&val) = v.first() {
                if val <= 5 {
                    info.rating = Some(val as u8);
                }
            }
        }
    }

    Ok(info)
}

/// Convert GPS rational value to decimal degrees.
pub(super) fn parse_gps_rational(value: &exif::Value) -> Option<f64> {
    if let exif::Value::Rational(v) = value {
        if v.len() >= 3 {
            let degrees = v[0].to_f64();
            let minutes = v[1].to_f64();
            let seconds = v[2].to_f64();
            return Some(degrees + minutes / 60.0 + seconds / 3600.0);
        }
    }
    None
}

/// Parse ASCII EXIF value and return the first non-empty string.
#[allow(dead_code)]
pub(super) fn parse_ascii_field(value: &exif::Value) -> Option<String> {
    if let exif::Value::Ascii(vec) = value {
        for s in vec {
            let trimmed = String::from_utf8_lossy(s).trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

// ── EXIF Write Helpers ────────────────────────────────────────────────────────

/// Build the list of EXIF tags to replace and the new fields from a write request.
///
/// Shared by JPEG and RAF write paths. Pure data conversion, no I/O.
pub(super) fn build_exif_changes(
    req: &ExifWriteRequest,
) -> Result<(Vec<Tag>, Vec<Field>), crate::error::AppError> {
    let mut tags_to_replace: Vec<Tag> = Vec::new();

    if req.datetime.is_some() {
        tags_to_replace.push(Tag::DateTimeOriginal);
        tags_to_replace.push(Tag::DateTime);
    }
    if req.camera_make.is_some() {
        tags_to_replace.push(Tag::Make);
    }
    if req.camera_model.is_some() {
        tags_to_replace.push(Tag::Model);
    }
    if req.lens_model.is_some() {
        tags_to_replace.push(Tag::LensModel);
    }
    if req.focal_length.is_some() {
        tags_to_replace.push(Tag::FocalLength);
    }
    if req.shutter_speed.is_some() {
        tags_to_replace.push(Tag::ExposureTime);
    }
    if req.aperture.is_some() {
        tags_to_replace.push(Tag::FNumber);
    }
    if req.iso.is_some() {
        tags_to_replace.push(Tag::PhotographicSensitivity);
    }
    if req.gps_latitude.is_some() || req.gps_longitude.is_some() {
        tags_to_replace.push(Tag::GPSVersionID);
        tags_to_replace.push(Tag::GPSLatitudeRef);
        tags_to_replace.push(Tag::GPSLatitude);
        tags_to_replace.push(Tag::GPSLongitudeRef);
        tags_to_replace.push(Tag::GPSLongitude);
    }
    if req.rating.is_some() {
        tags_to_replace.push(Tag(Context::Tiff, 0x4746)); // Rating
        tags_to_replace.push(Tag(Context::Tiff, 0x4749)); // RatingPercent
    }

    let mut new_fields: Vec<Field> = Vec::new();

    if let Some(ref dt) = req.datetime {
        let ascii_val = Value::Ascii(vec![dt.as_bytes().to_vec()]);
        new_fields.push(Field {
            tag: Tag::DateTimeOriginal,
            ifd_num: In::PRIMARY,
            value: ascii_val.clone(),
        });
        new_fields.push(Field {
            tag: Tag::DateTime,
            ifd_num: In::PRIMARY,
            value: ascii_val,
        });
    }

    if let Some(ref make) = req.camera_make {
        new_fields.push(Field {
            tag: Tag::Make,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![make.as_bytes().to_vec()]),
        });
    }

    if let Some(ref model) = req.camera_model {
        new_fields.push(Field {
            tag: Tag::Model,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![model.as_bytes().to_vec()]),
        });
    }

    if let Some(ref lens) = req.lens_model {
        new_fields.push(Field {
            tag: Tag::LensModel,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![lens.as_bytes().to_vec()]),
        });
    }

    if let Some(fl) = req.focal_length {
        let num = (fl * 1000.0).round() as u32;
        new_fields.push(Field {
            tag: Tag::FocalLength,
            ifd_num: In::PRIMARY,
            value: Value::Rational(vec![Rational { num, denom: 1000 }]),
        });
    }

    if let Some(ref ss) = req.shutter_speed {
        let (num, denom) = parse_shutter_speed(ss).ok_or_else(|| {
            crate::error::AppError::General(format!(
                "Invalid shutter speed format: '{}'. Use '1/500' or '2'.",
                ss
            ))
        })?;
        new_fields.push(Field {
            tag: Tag::ExposureTime,
            ifd_num: In::PRIMARY,
            value: Value::Rational(vec![Rational { num, denom }]),
        });
    }

    if let Some(ap) = req.aperture {
        let num = (ap * 100.0).round() as u32;
        new_fields.push(Field {
            tag: Tag::FNumber,
            ifd_num: In::PRIMARY,
            value: Value::Rational(vec![Rational { num, denom: 100 }]),
        });
    }

    if let Some(iso) = req.iso {
        new_fields.push(Field {
            tag: Tag::PhotographicSensitivity,
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![iso.min(65535) as u16]),
        });
    }

    if let (Some(lat), Some(lon)) = (req.gps_latitude, req.gps_longitude) {
        let lat_ref = if lat >= 0.0 { "N" } else { "S" };
        let lon_ref = if lon >= 0.0 { "E" } else { "W" };
        let lat_dms = decimal_degrees_to_dms(lat.abs());
        let lon_dms = decimal_degrees_to_dms(lon.abs());

        new_fields.push(Field {
            tag: Tag::GPSVersionID,
            ifd_num: In::PRIMARY,
            value: Value::Byte(vec![2, 3, 0, 0]),
        });
        new_fields.push(Field {
            tag: Tag::GPSLatitudeRef,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![lat_ref.as_bytes().to_vec()]),
        });
        new_fields.push(Field {
            tag: Tag::GPSLatitude,
            ifd_num: In::PRIMARY,
            value: Value::Rational(lat_dms),
        });
        new_fields.push(Field {
            tag: Tag::GPSLongitudeRef,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![lon_ref.as_bytes().to_vec()]),
        });
        new_fields.push(Field {
            tag: Tag::GPSLongitude,
            ifd_num: In::PRIMARY,
            value: Value::Rational(lon_dms),
        });
    }

    if let Some(rating) = req.rating {
        if rating > 5 {
            return Err(crate::error::AppError::General(
                "Rating must be between 0 and 5".to_string(),
            ));
        }
        new_fields.push(Field {
            tag: Tag(Context::Tiff, 0x4746),
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![rating as u16]),
        });
        new_fields.push(Field {
            tag: Tag(Context::Tiff, 0x4749),
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![(rating as u16) * 20]),
        });
    }

    Ok((tags_to_replace, new_fields))
}

/// Read existing EXIF from JPEG data, merge with new fields, and serialize.
///
/// Returns the raw EXIF bytes (TIFF format) ready to be wrapped in an APP1 segment.
pub(super) fn build_merged_exif_bytes(
    jpeg_data: &[u8],
    tags_to_replace: &[Tag],
    new_fields: &[Field],
) -> Result<Vec<u8>, crate::error::AppError> {
    let mut cursor = Cursor::new(jpeg_data);
    let exif_reader = exif::Reader::new();

    let mut kept_fields: Vec<Field> = Vec::new();
    match exif_reader.read_from_container(&mut cursor) {
        Ok(existing_exif) => {
            kept_fields = existing_exif
                .fields()
                .filter(|f| !tags_to_replace.contains(&f.tag))
                .cloned()
                .collect();
        }
        Err(_) => {
            // No existing EXIF — start fresh
        }
    }

    let mut merged_writer = ExifWriter::new();
    for field in &kept_fields {
        merged_writer.push_field(field);
    }
    for field in new_fields {
        merged_writer.push_field(field);
    }

    let mut buf = Cursor::new(Vec::new());
    merged_writer
        .write(&mut buf, false)
        .map_err(|e| crate::error::AppError::Exif(format!("Failed to write EXIF: {}", e)))?;

    Ok(buf.into_inner())
}

/// Replace or insert the APP1 EXIF segment in JPEG data, returning new JPEG bytes.
///
/// 安全保证：
/// 1. 遇到 SOS (0xDA) / EOI (0xD9) 立即停止段扫描，原样拷贝熵编码数据与尾部附加图，
///    避免压缩数据中出现 0xFF 被误解析而损坏文件；
/// 2. 保留原本在最前面的 JFIF APP0 段位置；
/// 3. 若主图包含 Ultra HDR / MPF (APP2 "MPF\0") 段，根据主图长度变化与 MPF 位置位移，
///    自动修正 MP Entry 的主图大小与附加图相对偏移，避免写 EXIF 破坏 HDR Gain Map。
pub(super) fn build_jpeg_with_exif(
    original_jpeg: &[u8],
    exif_data: &[u8],
) -> Result<Vec<u8>, crate::error::AppError> {
    const SOI: [u8; 2] = [0xFF, 0xD8];
    const APP0: u8 = 0xE0;
    const APP1: u8 = 0xE1;
    const APP2: u8 = 0xE2;
    const SOS: u8 = 0xDA;
    const EOI: u8 = 0xD9;
    const EXIF_HEADER: [u8; 6] = [0x45, 0x78, 0x69, 0x66, 0x00, 0x00]; // "Exif\0\0"

    if original_jpeg.len() < 2 || original_jpeg[0..2] != SOI {
        return Err(crate::error::AppError::General(
            "Not a valid JPEG file".to_string(),
        ));
    }

    let exif_segment_size = 2 + 6 + exif_data.len(); // size field (2) + "Exif\0\0" (6) + data
    if exif_segment_size > 0xFFFF {
        return Err(crate::error::AppError::General(
            "EXIF data too large".to_string(),
        ));
    }

    // 1. 解析主图 SOS 之前的全部头部段（保留原始字节切片位置）
    struct SegmentSpan {
        marker: u8,
        /// 从 0xFF 起始到段末尾的完整范围
        start: usize,
        end: usize,
        is_exif: bool,
        is_mpf: bool,
    }

    let mut segments: Vec<SegmentSpan> = Vec::new();
    let mut pos = 2; // 跳过 SOI

    while pos + 1 < original_jpeg.len() {
        if original_jpeg[pos] != 0xFF {
            break;
        }
        let seg_start = pos;
        // 跳过连续 0xFF 填充字节
        while pos < original_jpeg.len() && original_jpeg[pos] == 0xFF {
            pos += 1;
        }
        if pos >= original_jpeg.len() {
            pos = seg_start;
            break;
        }
        let marker = original_jpeg[pos];
        pos += 1;

        // SOS 或 EOI：头部段结束，剩余部分（扫描数据 + 可能存在的 Ultra HDR 第二张 JPEG）整块原样拷贝
        if marker == SOS || marker == EOI {
            pos = seg_start;
            break;
        }

        // 无负载标记（RST0..7, SOI, TEM）
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            segments.push(SegmentSpan {
                marker,
                start: seg_start,
                end: pos,
                is_exif: false,
                is_mpf: false,
            });
            continue;
        }

        if pos + 2 > original_jpeg.len() {
            pos = seg_start;
            break;
        }
        let seg_size = u16::from_be_bytes([original_jpeg[pos], original_jpeg[pos + 1]]) as usize;
        if seg_size < 2 || pos + seg_size > original_jpeg.len() {
            pos = seg_start;
            break;
        }
        let payload = &original_jpeg[pos + 2..pos + seg_size];
        let is_exif = marker == APP1 && payload.len() >= 6 && payload[..6] == EXIF_HEADER;
        let is_mpf = marker == APP2 && payload.len() >= 4 && &payload[..4] == b"MPF\0";
        let seg_end = pos + seg_size;
        segments.push(SegmentSpan {
            marker,
            start: seg_start,
            end: seg_end,
            is_exif,
            is_mpf,
        });
        pos = seg_end;
    }

    let tail_start = pos;
    let new_exif_total_len = 2 + exif_segment_size;

    // 2. 重建输出：SOI + [保留前置 APP0] + 新 EXIF APP1 + 其余非 EXIF 段 + 剩余扫描/附加图数据
    let mut output = Vec::with_capacity(original_jpeg.len() + new_exif_total_len);
    output.extend_from_slice(&SOI);

    let mut exif_inserted = false;
    let mut old_mpf_start: Option<usize> = None;
    let mut new_mpf_start: Option<usize> = None;

    let write_new_exif = |out: &mut Vec<u8>| {
        out.push(0xFF);
        out.push(APP1);
        out.extend_from_slice(&(exif_segment_size as u16).to_be_bytes());
        out.extend_from_slice(&EXIF_HEADER);
        out.extend_from_slice(exif_data);
    };

    for seg in &segments {
        if seg.is_exif {
            continue;
        }
        // JFIF APP0 保持在 SOI 之后第一位；遇到首个非 APP0 段前插入新 EXIF
        if !exif_inserted && seg.marker != APP0 {
            write_new_exif(&mut output);
            exif_inserted = true;
        }
        if seg.is_mpf {
            old_mpf_start = Some(seg.start);
            new_mpf_start = Some(output.len());
        }
        output.extend_from_slice(&original_jpeg[seg.start..seg.end]);
    }

    if !exif_inserted {
        write_new_exif(&mut output);
    }

    let new_tail_start = output.len();
    output.extend_from_slice(&original_jpeg[tail_start..]);

    // 3. 若存在 MPF 段，修正其中主图尺寸与附加图偏移（保护 Ultra HDR Gain Map）
    if let (Some(old_mpf), Some(new_mpf)) = (old_mpf_start, new_mpf_start) {
        let primary_delta = new_tail_start as isize - tail_start as isize;
        let mpf_shift = new_mpf as isize - old_mpf as isize;
        if primary_delta != 0 || mpf_shift != 0 {
            patch_mpf_segment(&mut output, new_mpf, primary_delta, mpf_shift);
        }
    }

    Ok(output)
}

/// 修正 JPEG APP2 MPF 段中的主图大小与后续附加图偏移。
///
/// 根据 CIPA DC-007：
/// - Entry[0] 为主图：size += primary_delta，offset 固定为 0；
/// - Entry[i>=1] 为附加图：offset 相对 MP Endian 字段（MPF 段起点 + 8），
///   当主图长度变化 `primary_delta` 且 MPF 自身平移 `mpf_shift` 时，
///   `new_offset = old_offset + (primary_delta - mpf_shift)`。
fn patch_mpf_segment(
    jpeg: &mut [u8],
    mpf_seg_start: usize,
    primary_delta: isize,
    mpf_shift: isize,
) {
    if mpf_seg_start + 16 > jpeg.len() {
        return;
    }
    let seg_len = u16::from_be_bytes([jpeg[mpf_seg_start + 2], jpeg[mpf_seg_start + 3]]) as usize;
    let seg_end = mpf_seg_start + 2 + seg_len;
    if seg_end > jpeg.len() || seg_len < 16 {
        return;
    }
    let payload_start = mpf_seg_start + 4;
    if &jpeg[payload_start..payload_start + 4] != b"MPF\0" {
        return;
    }

    let tiff_base = payload_start + 4; // 即 mpf_seg_start + 8
    let bo = match &jpeg[tiff_base..tiff_base + 2] {
        b"II" => TiffByteOrder::LittleEndian,
        b"MM" => TiffByteOrder::BigEndian,
        _ => return,
    };
    if read_u16(jpeg, tiff_base + 2, bo) != 42 {
        return;
    }

    let ifd_offset = read_u32(jpeg, tiff_base + 4, bo) as usize;
    let ifd_pos = tiff_base + ifd_offset;
    if ifd_pos + 2 > seg_end {
        return;
    }
    let tag_count = read_u16(jpeg, ifd_pos, bo) as usize;
    if ifd_pos + 2 + tag_count * 12 > seg_end {
        return;
    }

    let mut num_images: usize = 0;
    let mut entries_rel_offset: Option<usize> = None;

    for i in 0..tag_count {
        let e = ifd_pos + 2 + i * 12;
        let tag = read_u16(jpeg, e, bo);
        match tag {
            0xB001 => num_images = read_u32(jpeg, e + 8, bo) as usize,
            0xB002 => entries_rel_offset = Some(read_u32(jpeg, e + 8, bo) as usize),
            _ => {}
        }
    }

    let Some(entries_rel) = entries_rel_offset else {
        return;
    };
    let entries_pos = tiff_base + entries_rel;
    if num_images == 0 || entries_pos + num_images * 16 > seg_end {
        return;
    }

    let offset_delta = primary_delta - mpf_shift;
    for idx in 0..num_images {
        let entry_pos = entries_pos + idx * 16;
        if idx == 0 {
            let old_size = read_u32(jpeg, entry_pos + 4, bo) as isize;
            if let Ok(new_size) = u32::try_from(old_size + primary_delta) {
                write_u32_slice(jpeg, entry_pos + 4, new_size, bo);
            }
        } else {
            let old_offset = read_u32(jpeg, entry_pos + 8, bo);
            if old_offset > 0 {
                if let Ok(new_offset) = u32::try_from(old_offset as isize + offset_delta) {
                    write_u32_slice(jpeg, entry_pos + 8, new_offset, bo);
                }
            }
        }
    }
}

fn write_u32_slice(data: &mut [u8], offset: usize, val: u32, bo: TiffByteOrder) {
    let bytes = match bo {
        TiffByteOrder::LittleEndian => val.to_le_bytes(),
        TiffByteOrder::BigEndian => val.to_be_bytes(),
    };
    data[offset..offset + 4].copy_from_slice(&bytes);
}

/// 单次流式扫描 JPEG 头部，同时提取：
/// - `ExifInfo`（若有 APP1 EXIF）
/// - `is_hdr`（命中 ISO 21496-1 APP2 或 Adobe XMP `hdrgm:Version`）
/// - `dimensions`（SOF0/1/2/3 像素宽高，作无 EXIF 尺寸时的兜底）
///
/// 非 APP1/APP2/SOF 段直接跳过而不分配堆内存，一次文件打开完成原本需要 2~3 次打开的工作。
pub(super) fn read_jpeg_header_metadata(
    file_path: &Path,
) -> Result<(Option<ExifInfo>, bool, Option<(u32, u32)>), crate::error::AppError> {
    use std::io::{BufReader, Read, Seek, SeekFrom};

    const HEADER_LIMIT: u64 = 512 * 1024;
    let file = std::fs::File::open(file_path)?;
    let mut reader = BufReader::with_capacity(16 * 1024, file);

    let mut soi = [0u8; 2];
    if reader.read_exact(&mut soi).is_err() || soi != [0xFF, 0xD8] {
        return Ok((None, false, None));
    }

    let mut exif_info: Option<ExifInfo> = None;
    let mut is_hdr = false;
    let mut dimensions: Option<(u32, u32)> = None;
    let mut seg_buf: Vec<u8> = Vec::new();
    let mut bytes_seen: u64 = 2;

    loop {
        if bytes_seen >= HEADER_LIMIT {
            break;
        }
        let mut marker = [0u8; 2];
        if reader.read_exact(&mut marker).is_err() || marker[0] != 0xFF {
            break;
        }
        bytes_seen += 2;

        let mut code = marker[1];
        while code == 0xFF {
            let mut next = [0u8; 1];
            if reader.read_exact(&mut next).is_err() {
                return Ok((exif_info, is_hdr, dimensions));
            }
            bytes_seen += 1;
            code = next[0];
        }

        // SOS / EOI：头部结束
        if code == 0xDA || code == 0xD9 {
            break;
        }

        // 无长度字段标记
        if code == 0x01 || (0xD0..=0xD8).contains(&code) {
            continue;
        }

        let mut len_buf = [0u8; 2];
        if reader.read_exact(&mut len_buf).is_err() {
            break;
        }
        bytes_seen += 2;
        let len = u16::from_be_bytes(len_buf) as usize;
        if len < 2 {
            break;
        }
        let payload_len = len - 2;
        bytes_seen += payload_len as u64;

        let is_sof = matches!(
            code,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        );

        let need_payload = match code {
            0xE1 => exif_info.is_none() || !is_hdr,
            0xE2 => !is_hdr,
            _ if is_sof => dimensions.is_none(),
            _ => false,
        };

        if !need_payload {
            if reader.seek(SeekFrom::Current(payload_len as i64)).is_err() {
                break;
            }
            continue;
        }

        seg_buf.resize(payload_len, 0);
        if reader.read_exact(&mut seg_buf).is_err() {
            break;
        }

        match code {
            0xE1 => {
                if exif_info.is_none() && seg_buf.starts_with(b"Exif\0\0") {
                    if let Ok(parsed) = exif::Reader::new().read_raw(seg_buf[6..].to_vec()) {
                        if let Ok(info) = parse_exif_data(&parsed) {
                            exif_info = Some(info);
                        }
                    }
                } else if !is_hdr
                    && seg_buf.starts_with(b"http://ns.adobe.com/xap/1.0/")
                    && seg_buf
                        .windows(b"hdrgm:Version".len())
                        .any(|w| w == b"hdrgm:Version")
                {
                    is_hdr = true;
                }
            }
            0xE2 => {
                if !is_hdr && seg_buf.starts_with(b"urn:iso:std:iso:ts:21496") {
                    is_hdr = true;
                }
            }
            _ if is_sof && payload_len >= 5 => {
                let h = u16::from_be_bytes([seg_buf[1], seg_buf[2]]) as u32;
                let w = u16::from_be_bytes([seg_buf[3], seg_buf[4]]) as u32;
                if w > 0 && h > 0 {
                    dimensions = Some((w, h));
                }
            }
            _ => {}
        }
    }

    Ok((exif_info, is_hdr, dimensions))
}

// ── Utility functions ─────────────────────────────────────────────────────────

/// Parse a shutter speed string into (numerator, denominator).
///
/// Accepts:
/// - `"1/500"` -> `(1, 500)`
/// - `"2"` or `"2.0"` -> `(2, 1)`
/// - `"0.5"` -> `(1, 2)`
pub(super) fn parse_shutter_speed(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    if let Some(slash_pos) = s.find('/') {
        let num: u32 = s[..slash_pos].trim().parse().ok()?;
        let denom: u32 = s[slash_pos + 1..].trim().parse().ok()?;
        if denom == 0 {
            return None;
        }
        Some((num, denom))
    } else {
        let secs: f64 = s.parse().ok()?;
        if secs <= 0.0 {
            return None;
        }
        if secs >= 1.0 {
            Some((secs.round() as u32, 1))
        } else {
            let denom = (1.0 / secs).round() as u32;
            Some((1, denom))
        }
    }
}

/// Convert absolute decimal degrees to 3 DMS RATIONAL values.
pub(super) fn decimal_degrees_to_dms(decimal: f64) -> Vec<Rational> {
    let degrees = decimal.floor();
    let minutes_full = (decimal - degrees) * 60.0;
    let minutes = minutes_full.floor();
    let seconds = (minutes_full - minutes) * 60.0;
    let sec_numerator = (seconds * 1_000_000.0).round() as u32;

    vec![
        Rational { num: degrees as u32, denom: 1 },
        Rational { num: minutes as u32, denom: 1 },
        Rational { num: sec_numerator, denom: 1_000_000 },
    ]
}

// ── TIFF IFD Write Infrastructure ─────────────────────────────────────────────

/// Byte order for TIFF IFD operations
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum TiffByteOrder {
    LittleEndian,
    BigEndian,
}

/// A parsed IFD entry for TIFF write operations
#[derive(Debug, Clone)]
pub(super) struct TiffIfdEntry {
    pub tag: u16,
    pub field_type: u16,
    pub count: u32,
    pub value_offset: u32,
}

/// Read a u16 from data at a given offset, respecting byte order.
pub(super) fn read_u16(data: &[u8], offset: usize, bo: TiffByteOrder) -> u16 {
    match bo {
        TiffByteOrder::LittleEndian => u16::from_le_bytes([data[offset], data[offset + 1]]),
        TiffByteOrder::BigEndian => u16::from_be_bytes([data[offset], data[offset + 1]]),
    }
}

/// Read a u32 from data at a given offset, respecting byte order.
pub(super) fn read_u32(data: &[u8], offset: usize, bo: TiffByteOrder) -> u32 {
    match bo {
        TiffByteOrder::LittleEndian => {
            u32::from_le_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
        }
        TiffByteOrder::BigEndian => {
            u32::from_be_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
        }
    }
}

/// Write a u16 to data at a given offset, respecting byte order.
#[allow(dead_code)]
pub(super) fn write_u16(data: &mut Vec<u8>, offset: usize, val: u16, bo: TiffByteOrder) {
    let bytes = match bo {
        TiffByteOrder::LittleEndian => val.to_le_bytes(),
        TiffByteOrder::BigEndian => val.to_be_bytes(),
    };
    data[offset] = bytes[0];
    data[offset + 1] = bytes[1];
}

/// Write a u32 to data at a given offset, respecting byte order.
pub(super) fn write_u32(data: &mut Vec<u8>, offset: usize, val: u32, bo: TiffByteOrder) {
    let bytes = match bo {
        TiffByteOrder::LittleEndian => val.to_le_bytes(),
        TiffByteOrder::BigEndian => val.to_be_bytes(),
    };
    data[offset] = bytes[0];
    data[offset + 1] = bytes[1];
    data[offset + 2] = bytes[2];
    data[offset + 3] = bytes[3];
}

/// Append a u16 to data, respecting byte order.
pub(super) fn push_u16(data: &mut Vec<u8>, val: u16, bo: TiffByteOrder) {
    let bytes = match bo {
        TiffByteOrder::LittleEndian => val.to_le_bytes(),
        TiffByteOrder::BigEndian => val.to_be_bytes(),
    };
    data.extend_from_slice(&bytes);
}

/// Append a u32 to data, respecting byte order.
pub(super) fn push_u32(data: &mut Vec<u8>, val: u32, bo: TiffByteOrder) {
    let bytes = match bo {
        TiffByteOrder::LittleEndian => val.to_le_bytes(),
        TiffByteOrder::BigEndian => val.to_be_bytes(),
    };
    data.extend_from_slice(&bytes);
}

/// Parse the TIFF header from raw file data.
/// Returns (byte_order, ifd0_offset).
pub(super) fn parse_tiff_header(data: &[u8]) -> Result<(TiffByteOrder, u32), crate::error::AppError> {
    if data.len() < 8 {
        return Err(crate::error::AppError::General("File too small for TIFF header".to_string()));
    }

    let bo = match &data[0..2] {
        b"II" => TiffByteOrder::LittleEndian,
        b"MM" => TiffByteOrder::BigEndian,
        _ => return Err(crate::error::AppError::General("Invalid TIFF byte order marker".to_string())),
    };

    let version = read_u16(data, 2, bo);
    if version != 42 {
        return Err(crate::error::AppError::General(
            format!("Invalid TIFF version: {}, expected 42", version),
        ));
    }

    let ifd0_offset = read_u32(data, 4, bo);
    Ok((bo, ifd0_offset))
}

/// Parse an IFD at the given offset from raw data.
/// Returns (entries, next_ifd_offset).
pub(super) fn parse_ifd(data: &[u8], offset: u32, bo: TiffByteOrder) -> Result<(Vec<TiffIfdEntry>, u32), crate::error::AppError> {
    let offset = offset as usize;
    if offset + 2 > data.len() {
        return Err(crate::error::AppError::General("IFD offset beyond file bounds".to_string()));
    }

    let entry_count = read_u16(data, offset, bo) as usize;
    let entries_start = offset + 2;
    let entries_end = entries_start + entry_count * 12;

    if entries_end + 4 > data.len() {
        return Err(crate::error::AppError::General("IFD entries extend beyond file bounds".to_string()));
    }

    let mut entries = Vec::with_capacity(entry_count);
    for i in 0..entry_count {
        let e_offset = entries_start + i * 12;
        entries.push(TiffIfdEntry {
            tag: read_u16(data, e_offset, bo),
            field_type: read_u16(data, e_offset + 2, bo),
            count: read_u32(data, e_offset + 4, bo),
            value_offset: read_u32(data, e_offset + 8, bo),
        });
    }

    let next_ifd_offset = read_u32(data, entries_end, bo);
    Ok((entries, next_ifd_offset))
}

/// Serialize an IFD (entries + next_ifd_offset) into bytes.
pub(super) fn serialize_ifd(entries: &[TiffIfdEntry], next_ifd_offset: u32, bo: TiffByteOrder) -> Vec<u8> {
    let mut buf = Vec::with_capacity(2 + entries.len() * 12 + 4);
    push_u16(&mut buf, entries.len() as u16, bo);
    for entry in entries {
        push_u16(&mut buf, entry.tag, bo);
        push_u16(&mut buf, entry.field_type, bo);
        push_u32(&mut buf, entry.count, bo);
        push_u32(&mut buf, entry.value_offset, bo);
    }
    push_u32(&mut buf, next_ifd_offset, bo);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 同一 base name 的 TIF 与 JPG 会被批量任务并发写入，必须各自拿到独立的
    /// 临时文件路径。旧实现用 `stem.tmp`，两者共用 `48370003.tmp`，导致
    /// TIFF 内容被写进 `48370003.jpg`，另一边的 rename 报“找不到文件”。
    #[test]
    fn exif_temp_path_is_unique_per_target_and_per_call() {
        let tif = PathBuf::from(r"C:\photos\48370003.TIF");
        let jpg = PathBuf::from(r"C:\photos\48370003.jpg");

        assert_ne!(
            exif_temp_path(&tif),
            exif_temp_path(&jpg),
            "TIF 与同名 JPG 不能共用临时文件"
        );
        assert_ne!(
            exif_temp_path(&tif),
            exif_temp_path(&tif),
            "同一个目标连续两次写入也不能复用临时文件"
        );

        // rename 只有在同目录时才保证同卷原子性
        let tmp = exif_temp_path(&tif);
        assert_eq!(tmp.parent(), tif.parent());
        assert_ne!(tmp, tif);
    }
}
