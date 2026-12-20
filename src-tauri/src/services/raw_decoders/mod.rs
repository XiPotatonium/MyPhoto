// RAW / 非标准容器格式解析器模块

/// 富士 RAF 格式解析器（提取内嵌 JPEG 预览与头部元数据）
pub mod raf_decoder;

/// BMP 格式头部解析器
pub mod bmp_decoder;

/// Adobe DNG 格式解析器（提取 IFD 链与内嵌预览图）
pub mod dng_decoder;

/// 哈苏 / Imacon Flextight 3F (`.fff` / `.3f`) 与 16-bit 高精 TIFF 解码器
pub mod fff_decoder;
