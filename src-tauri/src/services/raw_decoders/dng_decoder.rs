use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use byteorder::{BigEndian, LittleEndian, ReadBytesExt};

/// DNG 字节序类型（DNG 基于 TIFF 格式）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DngByteOrder {
    LittleEndian,
    BigEndian,
}

/// DNG 文件头
#[derive(Debug)]
pub struct DngHeader {
    pub byte_order: DngByteOrder,
    pub ifd_offset: u32,
}

/// DNG IFD 条目
#[derive(Debug, Clone)]
pub struct DngIfdEntry {
    pub tag: u16,
    pub count: u32,
    pub value_offset: u32,
}

/// DNG IFD
#[derive(Debug)]
pub struct DngIfd {
    pub entries: Vec<DngIfdEntry>,
    pub next_ifd_offset: u32,
}

/// DNG 嵌入式预览数据
#[derive(Debug)]
pub struct DngPreviewData {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[inline]
fn read_u16_bo<R: Read>(reader: &mut R, bo: DngByteOrder) -> std::io::Result<u16> {
    match bo {
        DngByteOrder::LittleEndian => reader.read_u16::<LittleEndian>(),
        DngByteOrder::BigEndian => reader.read_u16::<BigEndian>(),
    }
}

#[inline]
fn read_u32_bo<R: Read>(reader: &mut R, bo: DngByteOrder) -> std::io::Result<u32> {
    match bo {
        DngByteOrder::LittleEndian => reader.read_u32::<LittleEndian>(),
        DngByteOrder::BigEndian => reader.read_u32::<BigEndian>(),
    }
}

fn parse_header<R: Read + Seek>(reader: &mut R) -> Result<DngHeader, Box<dyn std::error::Error>> {
    reader.seek(SeekFrom::Start(0))?;
    let mut order_bytes = [0u8; 2];
    reader.read_exact(&mut order_bytes)?;
    let byte_order = match &order_bytes {
        b"II" => DngByteOrder::LittleEndian,
        b"MM" => DngByteOrder::BigEndian,
        _ => return Err("无效的DNG字节序标识".into()),
    };

    let version = read_u16_bo(reader, byte_order)?;
    if version != 42 {
        return Err(format!("无效的DNG/TIFF版本号: {}, 期望42", version).into());
    }
    let ifd_offset = read_u32_bo(reader, byte_order)?;
    Ok(DngHeader {
        byte_order,
        ifd_offset,
    })
}

fn read_ifd<R: Read + Seek>(
    reader: &mut R,
    offset: u32,
    bo: DngByteOrder,
) -> Result<DngIfd, Box<dyn std::error::Error>> {
    reader.seek(SeekFrom::Start(offset as u64))?;
    let entry_count = read_u16_bo(reader, bo)? as usize;

    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        let tag = read_u16_bo(reader, bo)?;
        let _field_type = read_u16_bo(reader, bo)?;
        let count = read_u32_bo(reader, bo)?;
        let value_offset = read_u32_bo(reader, bo)?;
        entries.push(DngIfdEntry {
            tag,
            count,
            value_offset,
        });
    }

    let next_ifd_offset = read_u32_bo(reader, bo)?;
    Ok(DngIfd {
        entries,
        next_ifd_offset,
    })
}

fn read_u32_array<R: Read + Seek>(
    reader: &mut R,
    entry: &DngIfdEntry,
    bo: DngByteOrder,
) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    if entry.count == 0 {
        return Ok(Vec::new());
    }
    if entry.count == 1 {
        return Ok(vec![entry.value_offset]);
    }
    reader.seek(SeekFrom::Start(entry.value_offset as u64))?;
    let mut values = Vec::with_capacity(entry.count as usize);
    for _ in 0..entry.count {
        values.push(read_u32_bo(reader, bo)?);
    }
    Ok(values)
}

struct PreviewCandidate {
    width: u32,
    height: u32,
    compression: u16,
    /// 单段 (JPEGInterchangeFormat 或单 strip)
    single: Option<(u32, u32)>,
    /// 多 strip 情况
    strips: Option<(DngIfdEntry, DngIfdEntry)>,
}

fn inspect_ifd_preview(ifd: &DngIfd) -> Option<PreviewCandidate> {
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut compression: u16 = 0;
    let mut jpeg_offset: u32 = 0;
    let mut jpeg_len: u32 = 0;
    let mut strip_offsets: Option<DngIfdEntry> = None;
    let mut strip_counts: Option<DngIfdEntry> = None;

    for entry in &ifd.entries {
        match entry.tag {
            256 => width = entry.value_offset,
            257 => height = entry.value_offset,
            259 => compression = entry.value_offset as u16,
            273 => strip_offsets = Some(entry.clone()),
            279 => strip_counts = Some(entry.clone()),
            513 => jpeg_offset = entry.value_offset,
            514 => jpeg_len = entry.value_offset,
            _ => {}
        }
    }

    if jpeg_offset > 0 && jpeg_len > 0 {
        return Some(PreviewCandidate {
            width,
            height,
            compression,
            single: Some((jpeg_offset, jpeg_len)),
            strips: None,
        });
    }

    if let (Some(off), Some(cnt)) = (strip_offsets, strip_counts) {
        if off.count == 1 && cnt.count == 1 && off.value_offset > 0 && cnt.value_offset > 0 {
            return Some(PreviewCandidate {
                width,
                height,
                compression,
                single: Some((off.value_offset, cnt.value_offset)),
                strips: None,
            });
        }
        return Some(PreviewCandidate {
            width,
            height,
            compression,
            single: None,
            strips: Some((off, cnt)),
        });
    }

    None
}

fn read_candidate_bytes<R: Read + Seek>(
    reader: &mut R,
    cand: &PreviewCandidate,
    bo: DngByteOrder,
    max_len: Option<usize>,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if let Some((offset, len)) = cand.single {
        let to_read = match max_len {
            Some(limit) => (len as usize).min(limit),
            None => len as usize,
        };
        reader.seek(SeekFrom::Start(offset as u64))?;
        let mut data = vec![0u8; to_read];
        reader.read_exact(&mut data)?;
        return Ok(data);
    }

    if let Some((ref off_entry, ref cnt_entry)) = cand.strips {
        let offsets = read_u32_array(reader, off_entry, bo)?;
        let counts = read_u32_array(reader, cnt_entry, bo)?;
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        let cap = max_len.map(|l| total.min(l)).unwrap_or(total);
        let mut data = Vec::with_capacity(cap);
        for (i, &offset) in offsets.iter().enumerate() {
            if let Some(limit) = max_len {
                if data.len() >= limit {
                    break;
                }
            }
            let count = counts.get(i).copied().unwrap_or(0) as usize;
            let to_read = match max_len {
                Some(limit) => count.min(limit - data.len()),
                None => count,
            };
            if to_read == 0 {
                continue;
            }
            reader.seek(SeekFrom::Start(offset as u64))?;
            let start = data.len();
            data.resize(start + to_read, 0);
            reader.read_exact(&mut data[start..])?;
        }
        return Ok(data);
    }

    Ok(Vec::new())
}

/// 解析主 IFD、所有 SubIFD 以及第二个 IFD（仅打开一次文件）。
fn parse_all_ifds<R: Read + Seek>(
    reader: &mut R,
) -> Result<(DngHeader, Vec<DngIfd>), Box<dyn std::error::Error>> {
    let header = parse_header(reader)?;
    let main_ifd = read_ifd(reader, header.ifd_offset, header.byte_order)?;
    let mut ifds = Vec::new();

    // 收集 SubIFD 偏移量
    let sub_offsets: Vec<u32> = main_ifd
        .entries
        .iter()
        .find(|e| e.tag == 330)
        .and_then(|e| read_u32_array(reader, e, header.byte_order).ok())
        .unwrap_or_default();

    let next_ifd_offset = main_ifd.next_ifd_offset;
    ifds.push(main_ifd);

    for offset in sub_offsets {
        if offset > 0 {
            if let Ok(sub_ifd) = read_ifd(reader, offset, header.byte_order) {
                ifds.push(sub_ifd);
            }
        }
    }

    if next_ifd_offset > 0 {
        if let Ok(second_ifd) = read_ifd(reader, next_ifd_offset, header.byte_order) {
            ifds.push(second_ifd);
        }
    }

    Ok((header, ifds))
}

fn is_jpeg_magic(data: &[u8]) -> bool {
    data.len() >= 2 && data[0] == 0xFF && data[1] == 0xD8
}

/// 单句柄从 DNG 中提取分辨率最高的内嵌 JPEG 预览图（同时检查主 IFD 和所有 SubIFD）。
pub fn extract_best_preview<P: AsRef<Path>>(
    filename: P,
) -> Result<DngPreviewData, Box<dyn std::error::Error>> {
    let file = File::open(filename)?;
    let mut reader = BufReader::new(file);
    let (header, ifds) = parse_all_ifds(&mut reader)?;

    // 收集候选预览，按像素面积从大到小排序，优先选 JPEG 压缩（compression=7 或魔数 FFD8）
    let mut candidates: Vec<PreviewCandidate> =
        ifds.iter().filter_map(inspect_ifd_preview).collect();
    candidates.sort_by(|a, b| {
        let a_jpeg = a.compression == 7 || a.compression == 6;
        let b_jpeg = b.compression == 7 || b.compression == 6;
        b_jpeg.cmp(&a_jpeg).then_with(|| {
            let area_a = (a.width as u64) * (a.height as u64);
            let area_b = (b.width as u64) * (b.height as u64);
            area_b.cmp(&area_a)
        })
    });

    for cand in &candidates {
        // 先探查前 2 字节确认是否为标准 JPEG，避免误把 RAW Bayer 流当预览读出
        let head = match read_candidate_bytes(&mut reader, cand, header.byte_order, Some(2)) {
            Ok(h) => h,
            Err(_) => continue,
        };
        if !is_jpeg_magic(&head) {
            continue;
        }
        if let Ok(data) = read_candidate_bytes(&mut reader, cand, header.byte_order, None) {
            if is_jpeg_magic(&data) {
                return Ok(DngPreviewData {
                    data,
                    width: cand.width,
                    height: cand.height,
                });
            }
        }
    }

    Ok(DngPreviewData {
        data: Vec::new(),
        width: 0,
        height: 0,
    })
}

/// 单句柄从 DNG 中提取首个含有效预览的前缀字节（用于快速读取 EXIF 与尺寸）。
pub fn extract_preview_prefixes<P: AsRef<Path>>(
    filename: P,
    max_len: usize,
) -> Result<Vec<DngPreviewData>, Box<dyn std::error::Error>> {
    let file = File::open(filename)?;
    let mut reader = BufReader::new(file);
    let (header, ifds) = parse_all_ifds(&mut reader)?;

    let mut results = Vec::new();
    for ifd in &ifds {
        if let Some(cand) = inspect_ifd_preview(ifd) {
            if let Ok(data) =
                read_candidate_bytes(&mut reader, &cand, header.byte_order, Some(max_len))
            {
                results.push(DngPreviewData {
                    data,
                    width: cand.width,
                    height: cand.height,
                });
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_dng_extract_best_preview() {
        let test_file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("DSCF0409.dng");
        if !test_file.exists() {
            return;
        }

        let preview = extract_best_preview(&test_file).expect("提取DNG预览失败");
        assert!(preview.width > 0 && preview.height > 0);
        if !preview.data.is_empty() {
            assert!(is_jpeg_magic(&preview.data), "DNG预览应为JPEG格式");
        }

        let prefixes = extract_preview_prefixes(&test_file, 64 * 1024).expect("提取前缀失败");
        assert!(!prefixes.is_empty());
    }
}
