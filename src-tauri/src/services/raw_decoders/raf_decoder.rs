use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use byteorder::{BigEndian, ByteOrder};
#[cfg(test)]
use byteorder::ReadBytesExt;

const RAF_HEADER_SIZE: usize = 108;

/// RAF 文件头结构（单次 108 字节读取解析）
#[derive(Debug)]
pub struct RafHeader {
    pub offset_jpg_offset: u64,
    pub offset_jpg_length: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub offset_cfa_header_offset: u64,
    #[cfg_attr(not(test), allow(dead_code))]
    pub camera_str: String,
}

impl RafHeader {
    /// 从已打开的 reader 起始位置解析 RAF 头部（仅 1 次 108 字节读取）。
    pub fn parse_from_reader<R: Read>(reader: &mut R) -> Result<Self, Box<dyn std::error::Error>> {
        let mut buf = [0u8; RAF_HEADER_SIZE];
        reader.read_exact(&mut buf)?;

        if !buf[0..16].starts_with(b"FUJIFILMCCD-RAW") {
            return Err("Not a valid RAF file: missing FUJIFILMCCD-RAW magic".into());
        }

        let camera_str = String::from_utf8_lossy(&buf[28..60])
            .trim_end_matches('\0')
            .to_string();

        let jpg_offset = BigEndian::read_i32(&buf[84..88]);
        let jpg_length = BigEndian::read_i32(&buf[88..92]);
        let cfa_header_offset = BigEndian::read_i32(&buf[92..96]);

        if jpg_offset < 0 || jpg_length <= 0 {
            return Err(format!(
                "Invalid RAF JPEG region: offset={}, length={}",
                jpg_offset, jpg_length
            )
            .into());
        }

        Ok(RafHeader {
            offset_jpg_offset: jpg_offset as u64,
            offset_jpg_length: jpg_length as usize,
            offset_cfa_header_offset: cfa_header_offset.max(0) as u64,
            camera_str,
        })
    }

    #[cfg(test)]
    pub fn parse<P: AsRef<Path>>(filename: P) -> Result<Self, Box<dyn std::error::Error>> {
        let mut file = File::open(filename)?;
        Self::parse_from_reader(&mut file)
    }
}

/// 单句柄从 RAF 文件提取完整内嵌 JPEG（跳过 CFA 解析，减少 2 次文件打开与多余 IO）。
pub fn extract_embedded_jpeg<P: AsRef<Path>>(
    filename: P,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let file = File::open(filename)?;
    let mut reader = BufReader::new(file);
    let header = RafHeader::parse_from_reader(&mut reader)?;

    reader.seek(SeekFrom::Start(header.offset_jpg_offset))?;
    let mut data = vec![0u8; header.offset_jpg_length];
    reader.read_exact(&mut data)?;
    Ok(data)
}

/// 单句柄仅提取内嵌 JPEG 的前缀字节（最多 `max_len` 字节），用于快速读取 EXIF 与尺寸。
pub fn extract_embedded_jpeg_prefix<P: AsRef<Path>>(
    filename: P,
    max_len: usize,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let file = File::open(filename)?;
    let mut reader = BufReader::new(file);
    let header = RafHeader::parse_from_reader(&mut reader)?;

    let read_len = header.offset_jpg_length.min(max_len);
    reader.seek(SeekFrom::Start(header.offset_jpg_offset))?;
    let mut data = vec![0u8; read_len];
    reader.read_exact(&mut data)?;
    Ok(data)
}

/// 验证 RAF 文件内 CFA 记录数量（供测试校验结构完整性）。
#[cfg(test)]
pub fn read_cfa_record_count<P: AsRef<Path>>(
    filename: P,
) -> Result<i32, Box<dyn std::error::Error>> {
    let mut file = File::open(filename)?;
    let header = RafHeader::parse_from_reader(&mut file)?;
    file.seek(SeekFrom::Start(header.offset_cfa_header_offset))?;
    let count = file.read_i32::<BigEndian>()?;
    if !(0..=100).contains(&count) {
        return Err(format!("Invalid CFA record count: {}", count).into());
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_raf_extract_jpeg_and_prefix() {
        let test_file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("sample.RAF");
        if !test_file.exists() {
            return;
        }

        let header = RafHeader::parse(&test_file).expect("无法解析RAF头部");
        assert!(!header.camera_str.is_empty(), "相机信息应该不为空");
        assert!(header.offset_jpg_offset > 0);
        assert!(header.offset_jpg_length > 0);

        let jpeg = extract_embedded_jpeg(&test_file).expect("提取完整JPEG失败");
        assert_eq!(jpeg.len(), header.offset_jpg_length);
        assert_eq!(&jpeg[0..2], &[0xFF, 0xD8]);

        let prefix = extract_embedded_jpeg_prefix(&test_file, 64 * 1024).expect("提取前缀失败");
        assert_eq!(prefix.len(), header.offset_jpg_length.min(64 * 1024));
        assert_eq!(&prefix[0..2], &[0xFF, 0xD8]);

        let cfa_count = read_cfa_record_count(&test_file).expect("读取CFA记录数失败");
        assert!(cfa_count > 0);
    }
}
