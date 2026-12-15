use std::fs::File;
use std::io::Read;
use std::path::Path;

/// 仅从 BMP 文件前 54 字节头部读取图像像素尺寸，避免把几十 MB 的像素缓冲读入内存。
pub fn read_bmp_dimensions<P: AsRef<Path>>(
    filename: P,
) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    let mut file = File::open(filename)?;
    let mut header = [0u8; 54];
    file.read_exact(&mut header)?;

    if &header[0..2] != b"BM" {
        return Err("无效的BMP文件签名，期望'BM'".into());
    }

    let dib_header_size = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
    if dib_header_size < 40 {
        // BITMAPCOREHEADER (12 字节) 使用 16 位无符号宽高
        let width = u16::from_le_bytes([header[18], header[19]]) as u32;
        let height = u16::from_le_bytes([header[20], header[21]]) as u32;
        return Ok((width, height));
    }

    let width = i32::from_le_bytes([header[18], header[19], header[20], header[21]]).unsigned_abs();
    let height =
        i32::from_le_bytes([header[22], header[23], header[24], header[25]]).unsigned_abs();
    Ok((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_read_bmp_dimensions() {
        let test_file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("000010.BMP");
        if !test_file.exists() {
            return;
        }
        let (width, height) = read_bmp_dimensions(&test_file).expect("无法读取BMP尺寸");
        assert!(width > 0, "图像宽度应该大于0");
        assert!(height > 0, "图像高度应该大于0");
    }
}
