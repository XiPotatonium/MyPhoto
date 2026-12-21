//! 编辑态高精度源图加载服务（面向 `JPG / TIF / BMP / 3F(.fff) / PNG` 及 Ultra HDR）。
//!
//! 两条路径清晰分工：
//! 1. **编辑实时源（`load_edit_preview_packet` → `editsrc://`）**：
//!    - 常规照片直接保留 **100% 原生全分辨率**（零降采样、绝不牺牲清晰度）：
//!      * 8-bit SDR（`JPG / 8-bit TIF / BMP / PNG`）：`≤ 8192px` 且 `≤ 36MP` 直出原尺寸，打包为无损
//!        `RGBA8`（4 字节/像素，传输体积减半），由 GPU Ingest Pass (< 1ms) 线性化至 Linear Display P3；
//!      * 16-bit TIF / 3F：`≤ 5120px` 且 `≤ 20MP` 直出原尺寸，打包为无损 `RGBA16U`（8 字节/像素，
//!        跳过 CPU 端 `Vec<f32>` 与 `f16` 转换），由 GPU 原地线性化保留完整 16-bit 暗部精度；
//!      * Ultra HDR JPG：`≤ 5120px` 且 `≤ 20MP` 直出原尺寸，打包为 `RGBA16F` 保留 `> 1.0` 线性高光。
//!    - 仅对超大中画幅/大画幅扫描（超出上述预算）：首屏用高质量 `Lanczos3` 生成 4096px 锐利工作图
//!      （满足 4K/5K 屏 Fit 满物理像素锐度）；用户放大超过当前分辨率或查看 1:1 时，前端传 `?max=<gpuMax>`
//!      无缝升级至原生全分辨率。
//! 2. **全尺寸导出路径（`decode_full_linear_p3`）**：
//!    保留完整原生分辨率与 16-bit / Ultra HDR 线性动态范围，供 Rust `wgpu` 分块导出。

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use fast_image_resize::images::{Image as FirImage, ImageRef as FirImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use half::f16;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader};
use lru::LruCache;
use moxcms::{ColorProfile, Layout, TransformOptions};
use rayon::prelude::*;

use crate::error::AppError;
use crate::services::hdr_service;
use crate::services::raw_decoders::fff_decoder::{self, RawPixels};

/// `editsrc://` 默认模式：`0` 表示「智能原生全分辨率」——常规图零缩放，仅超大扫描图首屏 Lanczos3 4096px。
pub const DEFAULT_EDIT_PREVIEW_MAX_DIM: u32 = 0;

/// 显式上限允许的最大单边（对齐桌面 WebGPU 常见 `maxTextureDimension2D = 16384`）。
pub const MAX_EXPLICIT_EDIT_DIM: u32 = 16384;

/// 自动模式下的原生全分辨率直出预算：
/// - 8-bit SDR（4 B/px）：长边 ≤ 8192 且总像素 ≤ 36MP 直接 100% 原分辨率（≤ 144 MB）。
/// - 16-bit / Ultra HDR（8 B/px）：长边 ≤ 5120 且总像素 ≤ 20MP 直接 100% 原分辨率（≤ 160 MB）。
const AUTO_FULLRES_8BIT_MAX_DIM: u32 = 8192;
const AUTO_FULLRES_8BIT_MAX_PIXELS: u64 = 36_000_000;
const AUTO_FULLRES_16BIT_MAX_DIM: u32 = 5120;
const AUTO_FULLRES_16BIT_MAX_PIXELS: u64 = 20_000_000;
/// 仅当超出上述预算的超大扫描图，首屏降至 4096px Lanczos3（满足 4K/5K 屏 Fit 满物理像素锐度）。
const AUTO_HUGE_SCAN_INITIAL_DIM: u32 = 4096;

/// 内存缓存总字节预算（384 MB，至少保底保留当前图 + 预热图共 2 张，避免内存无限增长）。
const EDIT_SOURCE_CACHE_MAX_BYTES: usize = 384 * 1024 * 1024;
const EDIT_SOURCE_CACHE_MIN_ITEMS: usize = 2;
const EDIT_SOURCE_CACHE_HARD_CAP_ITEMS: usize = 16;

/// `MPES` 协议版本（v2：支持无损紧凑 `RGBA8` / `RGBA16U` / `RGBA16F`）。
pub const MPES_VERSION: u32 = 2;

/// 二进制头标志位（与前端 `src/editor/sourcePacket.ts` 严格一致）。
pub const FLAG_IS_NATIVE_HDR: u32 = 1 << 0;
pub const FLAG_IS_16BIT: u32 = 1 << 1;
pub const FLAG_IS_FLEXTIGHT_3F: u32 = 1 << 2;
pub const FLAG_HAS_EMBEDDED_ICC: u32 = 1 << 3;

/// `flags` bits 8..10：载荷像素格式。
pub const PIXEL_FMT_SHIFT: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum MpesPixelFormat {
    /// 8 B/px：Linear Display P3 `RGBA16F`（Ultra HDR / f32 TIFF）
    Rgba16fLinearP3 = 0,
    /// 4 B/px：编码域 sRGB `RGBA8`（GPU Ingest 做精确 sRGB EOTF + sRGB→P3 矩阵）
    Rgba8Srgb = 1,
    /// 4 B/px：编码域 Display P3 `RGBA8`（moxcms ICC 转换后，GPU Ingest 做精确 sRGB EOTF）
    Rgba8DisplayP3 = 2,
    /// 8 B/px：编码域 sRGB `RGBA16U`（16-bit TIF / 3F / PNG 无损直传，GPU 原地线性化）
    Rgba16uSrgb = 3,
    /// 8 B/px：编码域 Display P3 `RGBA16U`（16-bit ICC 转换后无损直传，GPU 原地线性化）
    Rgba16uDisplayP3 = 4,
}

/// 256 项 8-bit sRGB → 线性浮点查表（导出路径与 Ultra HDR 使用）。
static SRGB_EOTF_U8_LUT: LazyLock<[f32; 256]> = LazyLock::new(|| {
    let mut lut = [0.0f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = srgb_eotf(i as f32 / 255.0);
    }
    lut
});

/// 65536 项 16-bit sRGB → 线性浮点查表（导出路径使用，仅 256 KB）。
static SRGB_EOTF_U16_LUT: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..=65535u32)
        .map(|i| srgb_eotf(i as f32 / 65535.0))
        .collect()
});

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EditSourceCacheKey {
    path: PathBuf,
    file_len: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
    max_dim: u32,
}

impl EditSourceCacheKey {
    fn from_file(path: &Path, max_dim: u32) -> Result<Self, AppError> {
        let meta = std::fs::metadata(path)?;
        let (mtime_secs, mtime_nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()))
            .unwrap_or((0, 0));
        Ok(Self {
            path: path.to_path_buf(),
            file_len: meta.len(),
            mtime_secs,
            mtime_nanos,
            max_dim,
        })
    }
}

struct ByteBudgetCache {
    lru: LruCache<EditSourceCacheKey, Arc<Vec<u8>>>,
    total_bytes: usize,
}

impl ByteBudgetCache {
    fn new() -> Self {
        Self {
            lru: LruCache::new(NonZeroUsize::new(EDIT_SOURCE_CACHE_HARD_CAP_ITEMS).unwrap()),
            total_bytes: 0,
        }
    }

    fn get(&mut self, key: &EditSourceCacheKey) -> Option<Arc<Vec<u8>>> {
        self.lru.get(key).map(Arc::clone)
    }

    fn contains(&self, key: &EditSourceCacheKey) -> bool {
        self.lru.contains(key)
    }

    fn put(&mut self, key: EditSourceCacheKey, val: Arc<Vec<u8>>) {
        let added = val.len();
        if let Some(prev) = self.lru.put(key, val) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(added);

        while self.total_bytes > EDIT_SOURCE_CACHE_MAX_BYTES
            && self.lru.len() > EDIT_SOURCE_CACHE_MIN_ITEMS
        {
            if let Some((_, evicted)) = self.lru.pop_lru() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
            } else {
                break;
            }
        }
    }
}

static PREVIEW_CACHE: LazyLock<Mutex<ByteBudgetCache>> =
    LazyLock::new(|| Mutex::new(ByteBudgetCache::new()));

/// 单槽低优先级后台预热状态：快速切图时覆盖旧槽位，绝不堆积解码任务。
static PREWARM_SLOT: LazyLock<Mutex<Option<(PathBuf, u32)>>> = LazyLock::new(|| Mutex::new(None));
static PREWARM_RUNNING: AtomicBool = AtomicBool::new(false);

/// 全尺寸解码后的 Linear Display P3 图像（供导出管线使用）。
pub struct FullLinearImage {
    pub width: u32,
    pub height: u32,
    /// 紧凑 RGB f32（Linear Display P3，长度 = `width * height * 3`；HDR 图像像素值可 > 1.0）
    pub linear_p3_rgb: Vec<f32>,
    pub is_native_hdr: bool,
}

#[inline]
fn normalize_max_dim(max_dim: u32) -> u32 {
    if max_dim == 0 {
        0
    } else {
        max_dim.clamp(512, MAX_EXPLICIT_EDIT_DIM)
    }
}

/// `editsrc://` 响应体：普通无特殊 ICC 的 8-bit sRGB 文件直接透传压缩原字节（体积缩小 10–20×），
/// Ultra HDR / 16-bit / TIF / 3F / 带自定义 ICC 文件走无损 `MPES v2` 二进制包。
pub enum EditSourcePayload {
    /// 32 字节 `MPES v2` 头 + 无损像素（来自内存 LRU 缓存）
    Mpes(Arc<Vec<u8>>),
    /// 原始压缩图像字节 + MIME（`image/jpeg` / `image/png` / `image/bmp`），直供浏览器 C++ 解码并零拷贝上 GPU
    Compressed { bytes: Vec<u8>, mime: &'static str },
}

/// 根据 `allow_compressed` 自动选择「原始压缩快路径」或「无损 `MPES v2` 路径」。
/// 保证 Ultra HDR Gain Map、自定义非 sRGB ICC、16-bit PNG/TIF/3F、超大图 100% 走 `MPES v2`。
pub async fn load_edit_source_payload(
    file_path: &Path,
    max_dim: u32,
    allow_compressed: bool,
) -> Result<EditSourcePayload, AppError> {
    let normalized_dim = normalize_max_dim(max_dim);
    if allow_compressed && normalized_dim == 0 {
        if let Some(compressed) = try_read_fast_compressed_sdr(file_path).await? {
            return Ok(compressed);
        }
    }
    let mpes = load_edit_preview_packet(file_path, normalized_dim).await?;
    Ok(EditSourcePayload::Mpes(mpes))
}

async fn try_read_fast_compressed_sdr(file_path: &Path) -> Result<Option<EditSourcePayload>, AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mime: &'static str = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "bmp" => "image/bmp",
        _ => return Ok(None),
    };

    let bytes = tokio::fs::read(file_path).await?;
    let ok = match mime {
        "image/jpeg" => probe_fast_sdr_jpeg(&bytes),
        "image/png" => probe_fast_sdr_png(&bytes),
        "image/bmp" => probe_fast_sdr_bmp(&bytes),
        _ => false,
    };

    if ok {
        Ok(Some(EditSourcePayload::Compressed { bytes, mime }))
    } else {
        Ok(None)
    }
}

/// 检查内嵌 ICC Profile 是否在数学上严格等价于标准 sRGB（抽样 5 个代表点，耗时 ~0.05ms）。
fn is_icc_equivalent_to_srgb(icc_bytes: &[u8]) -> bool {
    let Ok(src_profile) = ColorProfile::new_from_slice(icc_bytes) else {
        return false;
    };
    let srgb_profile = ColorProfile::new_srgb();
    let Ok(transform) = src_profile.create_transform_8bit(
        Layout::Rgb,
        &srgb_profile,
        Layout::Rgb,
        TransformOptions::default(),
    ) else {
        return false;
    };
    let sample_in: [u8; 15] = [
        255, 0, 0,
        0, 255, 0,
        0, 0, 255,
        128, 128, 128,
        64, 192, 128,
    ];
    let mut sample_out = [0u8; 15];
    if transform.transform(&sample_in, &mut sample_out).is_err() {
        return false;
    }
    sample_in
        .iter()
        .zip(sample_out.iter())
        .all(|(&a, &b)| a.abs_diff(b) <= 1)
}

/// 0.05ms JPEG 文件头探测：仅当确认是标准 8-bit 3 通道 sRGB SDR（无 Ultra HDR Gain Map、无自定义非 sRGB ICC、
/// 分辨率在 8-bit 原生预算内）时放行压缩直传。
pub fn probe_fast_sdr_jpeg(bytes: &[u8]) -> bool {
    if bytes.len() < 32 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return false;
    }

    let mut pos = 2usize;
    let mut sof_dims: Option<(u32, u32)> = None;
    let mut has_mpf = false;

    while pos + 2 <= bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;

        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if pos + 2 > bytes.len() {
            return false;
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return false;
        }
        let payload = &bytes[pos + 2..pos + seg_len];

        match marker {
            // APP1：若含 Ultra HDR / ISO 21496-1 Gain Map 元数据，必须走 MPES v2
            0xE1 => {
                if payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0") {
                    if let Ok(xml) = std::str::from_utf8(&payload[29..]) {
                        if xml.contains("hdrgm") || xml.contains("GainMap") {
                            return false;
                        }
                    }
                }
            }
            // APP2：检测 MPF（可能是 Ultra HDR 第二图）或 ISO 21496-1 增益图头
            0xE2 => {
                if payload.starts_with(b"MPF\0") {
                    has_mpf = true;
                } else if payload.starts_with(b"urn:iso:std:iso:ts:21496") {
                    return false;
                }
            }
            // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                if payload.len() < 6 {
                    return false;
                }
                let precision = payload[0];
                let h = u16::from_be_bytes([payload[1], payload[2]]) as u32;
                let w = u16::from_be_bytes([payload[3], payload[4]]) as u32;
                let components = payload[5];
                if precision != 8 || components != 3 || w == 0 || h == 0 {
                    return false;
                }
                sof_dims = Some((w, h));
            }
            _ => {}
        }

        pos += seg_len;
    }

    let Some((w, h)) = sof_dims else {
        return false;
    };
    if w.max(h) > AUTO_FULLRES_8BIT_MAX_DIM
        || (w as u64) * (h as u64) > AUTO_FULLRES_8BIT_MAX_PIXELS
    {
        return false;
    }

    // 若存在 MPF 段，二次确认并非 Ultra HDR Gain Map JPEG（避免漏判无主图 XMP 的 ISO 21496-1 变体）
    if has_mpf && hdr_service::unpack_ultra_hdr_jpeg(bytes).is_some() {
        return false;
    }

    // 若内嵌了非 sRGB ICC（例如 AdobeRGB / Display P3 / 胶片扫描仪特性文件），交回 Rust moxcms 精确管理
    if let Some(icc) = hdr_service::extract_jpeg_icc_profile(bytes) {
        if !is_icc_equivalent_to_srgb(&icc) {
            return false;
        }
    }

    true
}

/// 0.02ms PNG 文件头探测：仅放行 8-bit 纯 RGB sRGB PNG（无 Alpha 混色差异、无自定义 ICC/cICP、非 16-bit）。
pub fn probe_fast_sdr_png(bytes: &[u8]) -> bool {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 33 || &bytes[0..8] != PNG_SIG {
        return false;
    }

    let mut pos = 8usize;
    let mut dims: Option<(u32, u32)> = None;
    let mut has_srgb_chunk = false;
    let mut has_chrm_chunk = false;

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        if pos + 12 + len > bytes.len() {
            return false;
        }
        let data = &bytes[pos + 8..pos + 8 + len];

        match kind {
            b"IHDR" => {
                if len < 13 {
                    return false;
                }
                let w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                let bit_depth = data[8];
                let color_type = data[9];
                if w == 0 || h == 0 || bit_depth != 8 || color_type != 2 {
                    return false;
                }
                dims = Some((w, h));
            }
            b"iCCP" | b"cICP" => return false,
            b"sRGB" => has_srgb_chunk = true,
            b"cHRM" => has_chrm_chunk = true,
            b"IDAT" => break,
            _ => {}
        }

        pos += 12 + len;
    }

    if has_chrm_chunk && !has_srgb_chunk {
        return false;
    }

    let Some((w, h)) = dims else {
        return false;
    };
    w.max(h) <= AUTO_FULLRES_8BIT_MAX_DIM
        && (w as u64) * (h as u64) <= AUTO_FULLRES_8BIT_MAX_PIXELS
}

/// 0.005ms BMP 文件头探测：仅放行标准 24-bit 未压缩 sRGB BMP（无 V4/V5 内嵌 ICC）。
pub fn probe_fast_sdr_bmp(bytes: &[u8]) -> bool {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return false;
    }
    let dib_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    if dib_size < 40 {
        return false;
    }
    let raw_w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let raw_h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
    let bit_count = u16::from_le_bytes([bytes[28], bytes[29]]);
    let compression = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);
    if raw_w <= 0 || raw_h == 0 || bit_count != 24 || compression != 0 {
        return false;
    }

    // V4 / V5 BMP 若声明了非 sRGB 色彩空间或内嵌 ICC Profile，交回 Rust 路径
    if dib_size >= 108 && bytes.len() >= 74 {
        let cs_type = u32::from_le_bytes([bytes[70], bytes[71], bytes[72], bytes[73]]);
        // 0x73524742 = 'sRGB', 0x57696E20 = 'Win ', 0 = calibrated/unspecified
        if cs_type != 0 && cs_type != 0x7352_4742 && cs_type != 0x5769_6E20 {
            return false;
        }
    }

    let w = raw_w as u32;
    let h = raw_h.unsigned_abs();
    w.max(h) <= AUTO_FULLRES_8BIT_MAX_DIM
        && (w as u64) * (h as u64) <= AUTO_FULLRES_8BIT_MAX_PIXELS
}

/// 生成或从内存缓存读取 `editsrc://` 二进制包（32 字节 `MPES` v2 头 + 无损像素载荷）。
pub async fn load_edit_preview_packet(
    file_path: &Path,
    max_dim: u32,
) -> Result<Arc<Vec<u8>>, AppError> {
    let normalized_dim = normalize_max_dim(max_dim);
    let path_buf = file_path.to_path_buf();

    let key = tokio::task::spawn_blocking({
        let p = path_buf.clone();
        move || EditSourceCacheKey::from_file(&p, normalized_dim)
    })
    .await
    .map_err(|e| AppError::General(format!("edit source stat failed: {}", e)))??;

    if let Ok(mut guard) = PREVIEW_CACHE.lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit);
        }
    }

    let packet =
        tokio::task::spawn_blocking(move || decode_preview_mpes_fast(&path_buf, normalized_dim))
            .await
            .map_err(|e| AppError::General(format!("edit source decode task failed: {}", e)))??;

    let arc = Arc::new(packet);
    if let Ok(mut guard) = PREVIEW_CACHE.lock() {
        guard.put(key, Arc::clone(&arc));
    }
    Ok(arc)
}

/// 单槽覆盖式后台静默预热：只预热最新指定的 1 张图片到 `PREVIEW_CACHE`。
pub fn schedule_prewarm_edit_preview(file_path: PathBuf, max_dim: u32) {
    let normalized_dim = normalize_max_dim(max_dim);
    if let Ok(mut slot) = PREWARM_SLOT.lock() {
        *slot = Some((file_path, normalized_dim));
    }

    if PREWARM_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    tauri::async_runtime::spawn_blocking(|| {
        loop {
            let next = PREWARM_SLOT
                .lock()
                .ok()
                .and_then(|mut slot| slot.take());
            let Some((path, dim)) = next else {
                PREWARM_RUNNING.store(false, Ordering::Release);
                let has_more = PREWARM_SLOT
                    .lock()
                    .ok()
                    .map(|s| s.is_some())
                    .unwrap_or(false);
                if has_more
                    && PREWARM_RUNNING
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    continue;
                }
                break;
            };

            let Ok(key) = EditSourceCacheKey::from_file(&path, dim) else {
                continue;
            };
            let already_cached = PREVIEW_CACHE
                .lock()
                .map(|guard| guard.contains(&key))
                .unwrap_or(false);
            if already_cached {
                continue;
            }

            // 普通无自定义 ICC 的 8-bit SDR（JPG/PNG/BMP）在单图态直接走压缩流快路径，
            // 无需浪费 CPU/内存做 Rust 端预解码，仅预热 TIF / 3F / Ultra HDR / 自定义 ICC 等重解码格式。
            if dim == 0 {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp") {
                    if let Ok(raw) = std::fs::read(&path) {
                        let fast_ok = match ext.as_str() {
                            "jpg" | "jpeg" => probe_fast_sdr_jpeg(&raw),
                            "png" => probe_fast_sdr_png(&raw),
                            "bmp" => probe_fast_sdr_bmp(&raw),
                            _ => false,
                        };
                        if fast_ok {
                            continue;
                        }
                    }
                }
            }

            if let Ok(packet) = decode_preview_mpes_fast(&path, dim) {
                if let Ok(mut guard) = PREVIEW_CACHE.lock() {
                    guard.put(key, Arc::new(packet));
                }
            }
        }
    });
}

// ── 编辑源快路径（常规原分辨率零缩放 + 无损紧凑格式 + 超大图 Lanczos3）────────────

struct PreviewMeta {
    orig_width: u32,
    orig_height: u32,
    is_native_hdr: bool,
    is_16bit: bool,
    is_flextight_3f: bool,
    has_embedded_icc: bool,
    native_hdr_stops: f32,
}

/// 根据 `max_dim`（0=自动原生全分辨率策略，>0=显式单边上限）计算目标尺寸。
fn choose_target_dimensions(raw_w: u32, raw_h: u32, max_dim: u32, is_wide_16bit: bool) -> (u32, u32) {
    if raw_w == 0 || raw_h == 0 {
        return (1, 1);
    }
    if max_dim > 0 {
        return fit_dimensions(raw_w, raw_h, max_dim);
    }

    let long_edge = raw_w.max(raw_h);
    let pixels = (raw_w as u64) * (raw_h as u64);
    let (dim_cap, px_cap) = if is_wide_16bit {
        (AUTO_FULLRES_16BIT_MAX_DIM, AUTO_FULLRES_16BIT_MAX_PIXELS)
    } else {
        (AUTO_FULLRES_8BIT_MAX_DIM, AUTO_FULLRES_8BIT_MAX_PIXELS)
    };

    if long_edge <= dim_cap && pixels <= px_cap {
        (raw_w, raw_h)
    } else {
        fit_dimensions(raw_w, raw_h, AUTO_HUGE_SCAN_INITIAL_DIM)
    }
}

fn decode_preview_mpes_fast(file_path: &Path, max_dim: u32) -> Result<Vec<u8>, AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "tif" | "tiff" | "fff" | "3f" => decode_preview_tiff_or_fff(file_path, max_dim),
        "jpg" | "jpeg" => {
            let bytes = std::fs::read(file_path)?;
            decode_preview_jpeg_bytes(&bytes, max_dim)
        }
        "bmp" | "png" => decode_preview_standard(file_path, max_dim),
        "raf" => {
            let jpeg_data =
                crate::services::raw_decoders::raf_decoder::extract_embedded_jpeg(file_path)
                    .map_err(|e| AppError::General(format!("解码 RAF 预览失败: {}", e)))?;
            decode_preview_jpeg_bytes(&jpeg_data, max_dim)
        }
        "dng" => {
            let preview =
                crate::services::raw_decoders::dng_decoder::extract_best_preview(file_path)
                    .map_err(|e| AppError::General(format!("解码 DNG 预览失败: {}", e)))?;
            if preview.data.is_empty() {
                decode_preview_tiff_or_fff(file_path, max_dim)
            } else {
                decode_preview_jpeg_bytes(&preview.data, max_dim)
            }
        }
        _ => Err(AppError::General(format!("暂不支持编辑该格式: {}", ext))),
    }
}

fn oriented_dimensions(w: u32, h: u32, orientation: Orientation) -> (u32, u32) {
    if matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    ) {
        (h, w)
    } else {
        (w, h)
    }
}

fn decode_preview_tiff_or_fff(file_path: &Path, max_dim: u32) -> Result<Vec<u8>, AppError> {
    let decoded = fff_decoder::decode_tiff_or_fff_high_precision(file_path)?;
    let (orig_w, orig_h) = oriented_dimensions(decoded.width, decoded.height, decoded.orientation);
    let has_icc = decoded.icc_profile.is_some();
    let meta = PreviewMeta {
        orig_width: orig_w,
        orig_height: orig_h,
        is_native_hdr: false,
        is_16bit: decoded.is_16bit,
        is_flextight_3f: decoded.is_flextight_3f,
        has_embedded_icc: has_icc,
        native_hdr_stops: 0.0,
    };

    match decoded.pixels {
        RawPixels::Rgb8(buf) => {
            let (sw, sh) = choose_target_dimensions(decoded.width, decoded.height, max_dim, false);
            let working = if sw == decoded.width && sh == decoded.height {
                buf
            } else {
                resize_rgb8_sharp(&buf, decoded.width, decoded.height, sw, sh)?
            };
            Ok(pack_rgb8_mpes(
                &working,
                sw,
                sh,
                decoded.orientation,
                decoded.icc_profile.as_deref(),
                meta,
            ))
        }
        RawPixels::Rgb16(buf) => {
            let (sw, sh) = choose_target_dimensions(decoded.width, decoded.height, max_dim, true);
            let working = if sw == decoded.width && sh == decoded.height {
                buf
            } else {
                resize_rgb16_sharp(&buf, decoded.width, decoded.height, sw, sh)?
            };
            Ok(pack_rgb16_mpes(
                &working,
                sw,
                sh,
                decoded.orientation,
                decoded.icc_profile.as_deref(),
                meta,
            ))
        }
        RawPixels::Rgb32F(buf) => {
            let (sw, sh) = choose_target_dimensions(decoded.width, decoded.height, max_dim, true);
            let mut working = if sw == decoded.width && sh == decoded.height {
                buf
            } else {
                resize_rgbf32_sharp(&buf, decoded.width, decoded.height, sw, sh)?
            };
            convert_encoded_rgb_f32_to_linear_p3(&mut working, decoded.icc_profile.as_deref());
            let (dst_w, dst_h, oriented) =
                apply_orientation_rgb_f32(working, sw, sh, decoded.orientation);
            Ok(pack_mpes_from_linear_p3(dst_w, dst_h, &oriented, meta))
        }
    }
}

fn decode_preview_jpeg_bytes(bytes: &[u8], max_dim: u32) -> Result<Vec<u8>, AppError> {
    // 1. Ultra HDR JPEG：常规尺寸直出原分辨率，超大扫描 Lanczos3 4096px；保留 >1.0 线性高光
    if let Some(unpacked) = hdr_service::unpack_ultra_hdr_jpeg(bytes) {
        let orig_w = unpacked.width;
        let orig_h = unpacked.height;
        let (dst_w, dst_h) = choose_target_dimensions(orig_w, orig_h, max_dim, true);
        let has_icc = unpacked.icc_profile.is_some();

        let (base_lin, gain_buf) = if dst_w == orig_w && dst_h == orig_h {
            let lin = rgb8_to_linear_p3(&unpacked.base_rgb8, unpacked.icc_profile.as_deref());
            (lin, unpacked.gain_rgb8.clone())
        } else {
            let (small_base, small_gain) = rayon::join(
                || resize_rgb8_sharp(&unpacked.base_rgb8, orig_w, orig_h, dst_w, dst_h),
                || resize_rgb8_sharp(&unpacked.gain_rgb8, orig_w, orig_h, dst_w, dst_h),
            );
            let small_base = small_base?;
            let small_gain = small_gain?;
            let lin = rgb8_to_linear_p3(&small_base, unpacked.icc_profile.as_deref());
            (lin, small_gain)
        };

        let mut base_lin = base_lin;
        apply_gain_map_in_place(&mut base_lin, &gain_buf, &unpacked);

        return Ok(pack_mpes_from_linear_p3(
            dst_w,
            dst_h,
            &base_lin,
            PreviewMeta {
                orig_width: orig_w,
                orig_height: orig_h,
                is_native_hdr: true,
                is_16bit: false,
                is_flextight_3f: false,
                has_embedded_icc: has_icc,
                native_hdr_stops: unpacked.max_capacity_stops,
            },
        ));
    }

    // 2. 普通 SDR JPEG：直出无损 RGBA8（常规 ≤36MP 零缩放，传输减半、CPU 零浮点计算）
    let icc_profile = hdr_service::extract_jpeg_icc_profile(bytes);
    let has_icc = icc_profile.is_some();

    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder)?;
    let rgb8 = img.into_rgb8();
    let (raw_w, raw_h) = rgb8.dimensions();
    let (orig_w, orig_h) = oriented_dimensions(raw_w, raw_h, orientation);
    let (sw, sh) = choose_target_dimensions(raw_w, raw_h, max_dim, false);

    let working = if sw == raw_w && sh == raw_h {
        rgb8.into_raw()
    } else {
        resize_rgb8_sharp(rgb8.as_raw(), raw_w, raw_h, sw, sh)?
    };

    Ok(pack_rgb8_mpes(
        &working,
        sw,
        sh,
        orientation,
        icc_profile.as_deref(),
        PreviewMeta {
            orig_width: orig_w,
            orig_height: orig_h,
            is_native_hdr: false,
            is_16bit: false,
            is_flextight_3f: false,
            has_embedded_icc: has_icc,
            native_hdr_stops: 0.0,
        },
    ))
}

fn decode_preview_standard(file_path: &Path, max_dim: u32) -> Result<Vec<u8>, AppError> {
    let file = File::open(file_path)?;
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let icc_profile = decoder.icc_profile().ok().flatten().filter(|v| !v.is_empty());
    let has_icc = icc_profile.is_some();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder)?;

    let is_16bit = matches!(
        img,
        DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
    );

    if is_16bit {
        let rgb16 = img.into_rgb16();
        let (w, h) = rgb16.dimensions();
        let (orig_w, orig_h) = oriented_dimensions(w, h, orientation);
        let (sw, sh) = choose_target_dimensions(w, h, max_dim, true);
        let working = if sw == w && sh == h {
            rgb16.into_raw()
        } else {
            resize_rgb16_sharp(rgb16.as_raw(), w, h, sw, sh)?
        };
        return Ok(pack_rgb16_mpes(
            &working,
            sw,
            sh,
            orientation,
            icc_profile.as_deref(),
            PreviewMeta {
                orig_width: orig_w,
                orig_height: orig_h,
                is_native_hdr: false,
                is_16bit: true,
                is_flextight_3f: false,
                has_embedded_icc: has_icc,
                native_hdr_stops: 0.0,
            },
        ));
    }

    let (w, h, raw_rgb8) = if img.color().has_alpha() {
        let rgba8 = img.into_rgba8();
        let (w, h) = rgba8.dimensions();
        let mut flat = vec![0u8; (w as usize) * (h as usize) * 3];
        flat.par_chunks_exact_mut(3)
            .zip(rgba8.as_raw().par_chunks_exact(4))
            .for_each(|(dst, src)| {
                let a = src[3] as f32 / 255.0;
                let inv = 255.0 * (1.0 - a);
                dst[0] = (src[0] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
                dst[1] = (src[1] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
                dst[2] = (src[2] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
            });
        (w, h, flat)
    } else {
        let rgb8 = img.into_rgb8();
        let (w, h) = rgb8.dimensions();
        (w, h, rgb8.into_raw())
    };

    let (orig_w, orig_h) = oriented_dimensions(w, h, orientation);
    let (sw, sh) = choose_target_dimensions(w, h, max_dim, false);
    let working = if sw == w && sh == h {
        raw_rgb8
    } else {
        resize_rgb8_sharp(&raw_rgb8, w, h, sw, sh)?
    };

    Ok(pack_rgb8_mpes(
        &working,
        sw,
        sh,
        orientation,
        icc_profile.as_deref(),
        PreviewMeta {
            orig_width: orig_w,
            orig_height: orig_h,
            is_native_hdr: false,
            is_16bit: false,
            is_flextight_3f: false,
            has_embedded_icc: has_icc,
            native_hdr_stops: 0.0,
        },
    ))
}

// ── 全尺寸无损解码路径（专供 Rust wgpu 分块导出）──────────────────────────────────

/// 将任意受支持源图全尺寸高精度解码至 **Linear Display P3**（已应用 EXIF Orientation）。
pub fn decode_full_linear_p3(file_path: &Path) -> Result<FullLinearImage, AppError> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "tif" | "tiff" | "fff" | "3f" => decode_tiff_or_fff_to_linear_p3(file_path),
        "jpg" | "jpeg" => {
            let bytes = std::fs::read(file_path)?;
            decode_jpeg_bytes_to_linear_p3(&bytes)
        }
        "bmp" | "png" => decode_standard_to_linear_p3(file_path),
        "raf" => {
            let jpeg_data =
                crate::services::raw_decoders::raf_decoder::extract_embedded_jpeg(file_path)
                    .map_err(|e| AppError::General(format!("解码 RAF 预览失败: {}", e)))?;
            decode_jpeg_bytes_to_linear_p3(&jpeg_data)
        }
        "dng" => {
            let preview =
                crate::services::raw_decoders::dng_decoder::extract_best_preview(file_path)
                    .map_err(|e| AppError::General(format!("解码 DNG 预览失败: {}", e)))?;
            if preview.data.is_empty() {
                decode_tiff_or_fff_to_linear_p3(file_path)
            } else {
                decode_jpeg_bytes_to_linear_p3(&preview.data)
            }
        }
        _ => Err(AppError::General(format!("暂不支持编辑该格式: {}", ext))),
    }
}

fn decode_tiff_or_fff_to_linear_p3(file_path: &Path) -> Result<FullLinearImage, AppError> {
    let decoded = fff_decoder::decode_tiff_or_fff_high_precision(file_path)?;

    let rgb_f32 = match decoded.pixels {
        RawPixels::Rgb8(buf) => rgb8_to_linear_p3(&buf, decoded.icc_profile.as_deref()),
        RawPixels::Rgb16(buf) => rgb16_to_linear_p3(&buf, decoded.icc_profile.as_deref()),
        RawPixels::Rgb32F(mut buf) => {
            convert_encoded_rgb_f32_to_linear_p3(&mut buf, decoded.icc_profile.as_deref());
            buf
        }
    };

    let (width, height, oriented) =
        apply_orientation_rgb_f32(rgb_f32, decoded.width, decoded.height, decoded.orientation);

    Ok(FullLinearImage {
        width,
        height,
        linear_p3_rgb: oriented,
        is_native_hdr: false,
    })
}

fn decode_jpeg_bytes_to_linear_p3(bytes: &[u8]) -> Result<FullLinearImage, AppError> {
    if let Some(unpacked) = hdr_service::unpack_ultra_hdr_jpeg(bytes) {
        let mut base_f32 = rgb8_to_linear_p3(&unpacked.base_rgb8, unpacked.icc_profile.as_deref());
        apply_gain_map_in_place(&mut base_f32, &unpacked.gain_rgb8, &unpacked);

        return Ok(FullLinearImage {
            width: unpacked.width,
            height: unpacked.height,
            linear_p3_rgb: base_f32,
            is_native_hdr: true,
        });
    }

    let icc_profile = hdr_service::extract_jpeg_icc_profile(bytes);

    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    let rgb8 = img.into_rgb8();
    let (width, height) = rgb8.dimensions();

    let rgb_f32 = rgb8_to_linear_p3(rgb8.as_raw(), icc_profile.as_deref());

    Ok(FullLinearImage {
        width,
        height,
        linear_p3_rgb: rgb_f32,
        is_native_hdr: false,
    })
}

fn decode_standard_to_linear_p3(file_path: &Path) -> Result<FullLinearImage, AppError> {
    let file = File::open(file_path)?;
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let icc_profile = decoder.icc_profile().ok().flatten().filter(|v| !v.is_empty());
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);

    let is_16bit = matches!(
        img,
        DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
    );

    let (width, height, rgb_f32) = if is_16bit {
        let rgb16 = img.into_rgb16();
        let (w, h) = rgb16.dimensions();
        (w, h, rgb16_to_linear_p3(rgb16.as_raw(), icc_profile.as_deref()))
    } else if img.color().has_alpha() {
        let rgba8 = img.into_rgba8();
        let (w, h) = rgba8.dimensions();
        let mut flat = vec![0u8; (w as usize) * (h as usize) * 3];
        flat.par_chunks_exact_mut(3)
            .zip(rgba8.as_raw().par_chunks_exact(4))
            .for_each(|(dst, src)| {
                let a = src[3] as f32 / 255.0;
                let inv = 255.0 * (1.0 - a);
                dst[0] = (src[0] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
                dst[1] = (src[1] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
                dst[2] = (src[2] as f32 * a + inv).round().clamp(0.0, 255.0) as u8;
            });
        (w, h, rgb8_to_linear_p3(&flat, icc_profile.as_deref()))
    } else {
        let rgb8 = img.into_rgb8();
        let (w, h) = rgb8.dimensions();
        (w, h, rgb8_to_linear_p3(rgb8.as_raw(), icc_profile.as_deref()))
    };

    Ok(FullLinearImage {
        width,
        height,
        linear_p3_rgb: rgb_f32,
        is_native_hdr: false,
    })
}

// ── 高锐度 SIMD Lanczos3 缩放（仅在超大扫描图超出单次预算时使用，绝不用 Bilinear）──

fn resize_rgb8_sharp(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Result<Vec<u8>, AppError> {
    if sw == dw && sh == dh {
        return Ok(src.to_vec());
    }
    let src_view = FirImageRef::new(sw, sh, src, PixelType::U8x3)
        .map_err(|e| AppError::General(format!("构造 8-bit 缩放源失败: {}", e)))?;
    let mut dst_view = FirImage::new(dw, dh, PixelType::U8x3);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    resizer
        .resize(&src_view, &mut dst_view, &opts)
        .map_err(|e| AppError::General(format!("8-bit SIMD Lanczos3 缩放失败: {}", e)))?;
    Ok(dst_view.into_vec())
}

fn resize_rgb16_sharp(
    src: &[u16],
    sw: u32,
    sh: u32,
    dw: u32,
    dh: u32,
) -> Result<Vec<u16>, AppError> {
    if sw == dw && sh == dh {
        return Ok(src.to_vec());
    }
    let src_bytes: &[u8] = bytemuck::cast_slice(src);
    let src_view = FirImageRef::new(sw, sh, src_bytes, PixelType::U16x3)
        .map_err(|e| AppError::General(format!("构造 16-bit 缩放源失败: {}", e)))?;
    let mut dst_view = FirImage::new(dw, dh, PixelType::U16x3);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    resizer
        .resize(&src_view, &mut dst_view, &opts)
        .map_err(|e| AppError::General(format!("16-bit SIMD Lanczos3 缩放失败: {}", e)))?;
    let raw = dst_view.into_vec();
    Ok(bytemuck::cast_slice::<u8, u16>(&raw).to_vec())
}

fn resize_rgbf32_sharp(
    src: &[f32],
    sw: u32,
    sh: u32,
    dw: u32,
    dh: u32,
) -> Result<Vec<f32>, AppError> {
    if sw == dw && sh == dh {
        return Ok(src.to_vec());
    }
    let src_bytes: &[u8] = bytemuck::cast_slice(src);
    let src_view = FirImageRef::new(sw, sh, src_bytes, PixelType::F32x3)
        .map_err(|e| AppError::General(format!("构造浮点缩放源失败: {}", e)))?;
    let mut dst_view = FirImage::new(dw, dh, PixelType::F32x3);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    resizer
        .resize(&src_view, &mut dst_view, &opts)
        .map_err(|e| AppError::General(format!("浮点 SIMD Lanczos3 缩放失败: {}", e)))?;
    let raw = dst_view.into_vec();
    Ok(bytemuck::cast_slice::<u8, f32>(&raw).to_vec())
}

// ── 无损紧凑 MPES v2 打包（直接一步完成 ICC + 方向变换 + RGBA 对齐，零多余中间缓冲）──

fn write_mpes_header(
    packet: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    meta: &PreviewMeta,
    pixel_format: MpesPixelFormat,
) {
    let mut flags = (pixel_format as u32) << PIXEL_FMT_SHIFT;
    if meta.is_native_hdr {
        flags |= FLAG_IS_NATIVE_HDR;
    }
    if meta.is_16bit {
        flags |= FLAG_IS_16BIT;
    }
    if meta.is_flextight_3f {
        flags |= FLAG_IS_FLEXTIGHT_3F;
    }
    if meta.has_embedded_icc {
        flags |= FLAG_HAS_EMBEDDED_ICC;
    }

    packet[0..4].copy_from_slice(b"MPES");
    packet[4..8].copy_from_slice(&MPES_VERSION.to_le_bytes());
    packet[8..12].copy_from_slice(&dst_w.to_le_bytes());
    packet[12..16].copy_from_slice(&dst_h.to_le_bytes());
    packet[16..20].copy_from_slice(&meta.orig_width.to_le_bytes());
    packet[20..24].copy_from_slice(&meta.orig_height.to_le_bytes());
    packet[24..28].copy_from_slice(&flags.to_le_bytes());
    packet[28..32].copy_from_slice(&meta.native_hdr_stops.to_le_bytes());
}

/// 将 8-bit 源图（可选 ICC → Display P3）直接打包为 4 B/px `RGBA8` MPES（同时应用 EXIF 方向）。
fn pack_rgb8_mpes(
    rgb8: &[u8],
    sw: u32,
    sh: u32,
    orientation: Orientation,
    icc_bytes: Option<&[u8]>,
    meta: PreviewMeta,
) -> Vec<u8> {
    let mut converted_p3: Option<Vec<u8>> = None;
    if let Some(bytes) = icc_bytes {
        if let Ok(src_profile) = ColorProfile::new_from_slice(bytes) {
            let dst_profile = ColorProfile::new_display_p3();
            if let Ok(transform) = src_profile.create_transform_8bit(
                Layout::Rgb,
                &dst_profile,
                Layout::Rgb,
                TransformOptions::default(),
            ) {
                let mut out = vec![0u8; rgb8.len()];
                let ok = std::sync::atomic::AtomicBool::new(true);
                out.par_chunks_mut(92160)
                    .zip(rgb8.par_chunks(92160))
                    .for_each(|(dst_c, src_c)| {
                        if transform.transform(src_c, dst_c).is_err() {
                            ok.store(false, Ordering::Relaxed);
                        }
                    });
                if ok.load(Ordering::Relaxed) {
                    converted_p3 = Some(out);
                }
            }
        }
    }

    let (src_slice, pixel_format) = match &converted_p3 {
        Some(buf) => (buf.as_slice(), MpesPixelFormat::Rgba8DisplayP3),
        None => (rgb8, MpesPixelFormat::Rgba8Srgb),
    };

    let (dst_w, dst_h) = oriented_dimensions(sw, sh, orientation);
    let px_count = (dst_w as usize) * (dst_h as usize);
    let mut packet = vec![0u8; 32 + px_count * 4];
    write_mpes_header(&mut packet, dst_w, dst_h, &meta, pixel_format);

    let payload = &mut packet[32..];
    if orientation == Orientation::NoTransforms {
        payload
            .par_chunks_exact_mut(4)
            .zip(src_slice.par_chunks_exact(3))
            .for_each(|(d, s)| {
                d[0] = s[0];
                d[1] = s[1];
                d[2] = s[2];
                d[3] = 255;
            });
    } else {
        let sw_u = sw as usize;
        let sh_u = sh as usize;
        let dw_u = dst_w as usize;
        let dh_u = dst_h as usize;
        payload
            .par_chunks_exact_mut(dw_u * 4)
            .enumerate()
            .for_each(|(dy, dst_row)| {
                for dx in 0..dw_u {
                    let (sx, sy) = map_dst_to_src(dx, dy, sw_u, sh_u, dw_u, dh_u, orientation);
                    let si = (sy * sw_u + sx) * 3;
                    let di = dx * 4;
                    dst_row[di] = src_slice[si];
                    dst_row[di + 1] = src_slice[si + 1];
                    dst_row[di + 2] = src_slice[si + 2];
                    dst_row[di + 3] = 255;
                }
            });
    }

    packet
}

/// 将 16-bit 源图（可选 16-bit ICC → Display P3）直接无损打包为 8 B/px `RGBA16U` MPES。
fn pack_rgb16_mpes(
    rgb16: &[u16],
    sw: u32,
    sh: u32,
    orientation: Orientation,
    icc_bytes: Option<&[u8]>,
    meta: PreviewMeta,
) -> Vec<u8> {
    let mut converted_p3: Option<Vec<u16>> = None;
    if let Some(bytes) = icc_bytes {
        if let Ok(src_profile) = ColorProfile::new_from_slice(bytes) {
            let dst_profile = ColorProfile::new_display_p3();
            if let Ok(transform) = src_profile.create_transform_16bit(
                Layout::Rgb,
                &dst_profile,
                Layout::Rgb,
                TransformOptions::default(),
            ) {
                let mut out = vec![0u16; rgb16.len()];
                let ok = std::sync::atomic::AtomicBool::new(true);
                out.par_chunks_mut(92160)
                    .zip(rgb16.par_chunks(92160))
                    .for_each(|(dst_c, src_c)| {
                        if transform.transform(src_c, dst_c).is_err() {
                            ok.store(false, Ordering::Relaxed);
                        }
                    });
                if ok.load(Ordering::Relaxed) {
                    converted_p3 = Some(out);
                }
            }
        }
    }

    let (src_slice, pixel_format) = match &converted_p3 {
        Some(buf) => (buf.as_slice(), MpesPixelFormat::Rgba16uDisplayP3),
        None => (rgb16, MpesPixelFormat::Rgba16uSrgb),
    };

    let (dst_w, dst_h) = oriented_dimensions(sw, sh, orientation);
    let px_count = (dst_w as usize) * (dst_h as usize);
    let mut packet = vec![0u8; 32 + px_count * 8];
    write_mpes_header(&mut packet, dst_w, dst_h, &meta, pixel_format);

    let payload = &mut packet[32..];
    let max_u16 = 65535u16.to_le_bytes();
    if orientation == Orientation::NoTransforms {
        payload
            .par_chunks_exact_mut(8)
            .zip(src_slice.par_chunks_exact(3))
            .for_each(|(d, s)| {
                d[0..2].copy_from_slice(&s[0].to_le_bytes());
                d[2..4].copy_from_slice(&s[1].to_le_bytes());
                d[4..6].copy_from_slice(&s[2].to_le_bytes());
                d[6..8].copy_from_slice(&max_u16);
            });
    } else {
        let sw_u = sw as usize;
        let sh_u = sh as usize;
        let dw_u = dst_w as usize;
        let dh_u = dst_h as usize;
        payload
            .par_chunks_exact_mut(dw_u * 8)
            .enumerate()
            .for_each(|(dy, dst_row)| {
                for dx in 0..dw_u {
                    let (sx, sy) = map_dst_to_src(dx, dy, sw_u, sh_u, dw_u, dh_u, orientation);
                    let si = (sy * sw_u + sx) * 3;
                    let di = dx * 8;
                    dst_row[di..di + 2].copy_from_slice(&src_slice[si].to_le_bytes());
                    dst_row[di + 2..di + 4].copy_from_slice(&src_slice[si + 1].to_le_bytes());
                    dst_row[di + 4..di + 6].copy_from_slice(&src_slice[si + 2].to_le_bytes());
                    dst_row[di + 6..di + 8].copy_from_slice(&max_u16);
                }
            });
    }

    packet
}

/// 逆向映射：给定方向校正后的目标坐标 `(dx, dy)`，返回原始源图坐标 `(sx, sy)`，便于并行逐行写入。
#[inline]
fn map_dst_to_src(
    dx: usize,
    dy: usize,
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    orientation: Orientation,
) -> (usize, usize) {
    match orientation {
        Orientation::NoTransforms => (dx, dy),
        Orientation::FlipHorizontal => (dw - 1 - dx, dy),
        Orientation::Rotate180 => (dw - 1 - dx, dh - 1 - dy),
        Orientation::FlipVertical => (dx, dh - 1 - dy),
        // forward: (nx, ny) = (sh - 1 - sy, sx) => sx = dy, sy = sh - 1 - dx
        Orientation::Rotate90 => (dy, sh - 1 - dx),
        // forward: (nx, ny) = (sy, sw - 1 - sx) => sx = sw - 1 - dy, sy = dx
        Orientation::Rotate270 => (sw - 1 - dy, dx),
        // forward: (nx, ny) = (sy, sx) => sx = dy, sy = dx
        Orientation::Rotate90FlipH => (dy, dx),
        // forward: (nx, ny) = (sh - 1 - sy, sw - 1 - sx) => sx = sw - 1 - dy, sy = sh - 1 - dx
        Orientation::Rotate270FlipH => (sw - 1 - dy, sh - 1 - dx),
    }
}

// ── 色彩转换 + Gain Map 合成 + RGBA16F MPES 打包（Ultra HDR / f32 / 全尺寸导出）──

/// 8-bit 编码域 RGB → Linear Display P3（有 ICC 走 moxcms 8-bit + LUT；无 ICC 纯 LUT + 3×3 矩阵）。
fn rgb8_to_linear_p3(rgb8: &[u8], icc_bytes: Option<&[u8]>) -> Vec<f32> {
    let lut = &*SRGB_EOTF_U8_LUT;

    if let Some(bytes) = icc_bytes {
        if let Ok(src_profile) = ColorProfile::new_from_slice(bytes) {
            let dst_profile = ColorProfile::new_display_p3();
            if let Ok(transform) = src_profile.create_transform_8bit(
                Layout::Rgb,
                &dst_profile,
                Layout::Rgb,
                TransformOptions::default(),
            ) {
                let mut out = vec![0.0f32; rgb8.len()];
                out.par_chunks_mut(92160)
                    .zip(rgb8.par_chunks(92160))
                    .for_each(|(dst_f, src_u8)| {
                        let mut tmp_p3 = vec![0u8; src_u8.len()];
                        if transform.transform(src_u8, &mut tmp_p3).is_ok() {
                            for (d, &v) in dst_f.iter_mut().zip(tmp_p3.iter()) {
                                *d = lut[v as usize];
                            }
                        } else {
                            for (d, s) in dst_f.chunks_exact_mut(3).zip(src_u8.chunks_exact(3)) {
                                let r = lut[s[0] as usize];
                                let g = lut[s[1] as usize];
                                let b = lut[s[2] as usize];
                                d[0] = 0.822_462_0 * r + 0.177_538_0 * g;
                                d[1] = 0.033_194_2 * r + 0.966_805_8 * g;
                                d[2] = 0.017_082_6 * r + 0.072_397_4 * g + 0.910_520_0 * b;
                            }
                        }
                    });
                return out;
            }
        }
    }

    let mut out = vec![0.0f32; rgb8.len()];
    out.par_chunks_exact_mut(3)
        .zip(rgb8.par_chunks_exact(3))
        .for_each(|(d, s)| {
            let r = lut[s[0] as usize];
            let g = lut[s[1] as usize];
            let b = lut[s[2] as usize];
            d[0] = 0.822_462_0 * r + 0.177_538_0 * g;
            d[1] = 0.033_194_2 * r + 0.966_805_8 * g;
            d[2] = 0.017_082_6 * r + 0.072_397_4 * g + 0.910_520_0 * b;
        });
    out
}

/// 16-bit 编码域 RGB → Linear Display P3（全尺寸导出路径专用）。
fn rgb16_to_linear_p3(rgb16: &[u16], icc_bytes: Option<&[u8]>) -> Vec<f32> {
    let lut = &*SRGB_EOTF_U16_LUT;

    if let Some(bytes) = icc_bytes {
        if let Ok(src_profile) = ColorProfile::new_from_slice(bytes) {
            let dst_profile = ColorProfile::new_display_p3();
            if let Ok(transform) = src_profile.create_transform_16bit(
                Layout::Rgb,
                &dst_profile,
                Layout::Rgb,
                TransformOptions::default(),
            ) {
                let mut out = vec![0.0f32; rgb16.len()];
                out.par_chunks_mut(92160)
                    .zip(rgb16.par_chunks(92160))
                    .for_each(|(dst_f, src_u16)| {
                        let mut tmp_p3 = vec![0u16; src_u16.len()];
                        if transform.transform(src_u16, &mut tmp_p3).is_ok() {
                            for (d, &v) in dst_f.iter_mut().zip(tmp_p3.iter()) {
                                *d = lut[v as usize];
                            }
                        } else {
                            for (d, s) in dst_f.chunks_exact_mut(3).zip(src_u16.chunks_exact(3)) {
                                let r = lut[s[0] as usize];
                                let g = lut[s[1] as usize];
                                let b = lut[s[2] as usize];
                                d[0] = 0.822_462_0 * r + 0.177_538_0 * g;
                                d[1] = 0.033_194_2 * r + 0.966_805_8 * g;
                                d[2] = 0.017_082_6 * r + 0.072_397_4 * g + 0.910_520_0 * b;
                            }
                        }
                    });
                return out;
            }
        }
    }

    let mut out = vec![0.0f32; rgb16.len()];
    out.par_chunks_exact_mut(3)
        .zip(rgb16.par_chunks_exact(3))
        .for_each(|(d, s)| {
            let r = lut[s[0] as usize];
            let g = lut[s[1] as usize];
            let b = lut[s[2] as usize];
            d[0] = 0.822_462_0 * r + 0.177_538_0 * g;
            d[1] = 0.033_194_2 * r + 0.966_805_8 * g;
            d[2] = 0.017_082_6 * r + 0.072_397_4 * g + 0.910_520_0 * b;
        });
    out
}

fn convert_encoded_rgb_f32_to_linear_p3(rgb_f32: &mut [f32], icc_bytes: Option<&[u8]>) {
    if let Some(bytes) = icc_bytes {
        if let Ok(src_profile) = ColorProfile::new_from_slice(bytes) {
            let dst_profile = ColorProfile::new_display_p3();
            if let Ok(transform) = src_profile.create_transform_f32(
                Layout::Rgb,
                &dst_profile,
                Layout::Rgb,
                TransformOptions::default(),
            ) {
                rgb_f32.par_chunks_mut(92160).for_each(|chunk| {
                    let mut out = vec![0.0f32; chunk.len()];
                    if transform.transform(chunk, &mut out).is_ok() {
                        for (dst, &v) in chunk.iter_mut().zip(out.iter()) {
                            *dst = srgb_eotf(v);
                        }
                    } else {
                        for v in chunk.iter_mut() {
                            *v = srgb_eotf(*v);
                        }
                    }
                });
                return;
            }
        }
    }

    rgb_f32.par_chunks_exact_mut(3).for_each(|px| {
        let r = srgb_eotf(px[0]);
        let g = srgb_eotf(px[1]);
        let b = srgb_eotf(px[2]);
        px[0] = 0.822_462_0 * r + 0.177_538_0 * g;
        px[1] = 0.033_194_2 * r + 0.966_805_8 * g;
        px[2] = 0.017_082_6 * r + 0.072_397_4 * g + 0.910_520_0 * b;
    });
}

fn apply_gain_map_in_place(
    base_lin: &mut [f32],
    gain_rgb8: &[u8],
    unpacked: &hdr_service::UltraHdrUnpacked,
) {
    let gain_min = unpacked.gain_min;
    let gain_max = unpacked.gain_max;
    let inv_gamma = [
        1.0 / unpacked.gamma[0],
        1.0 / unpacked.gamma[1],
        1.0 / unpacked.gamma[2],
    ];
    let off_sdr = unpacked.offset_sdr;
    let off_hdr = unpacked.offset_hdr;
    let sign = if unpacked.base_is_hdr { -1.0f32 } else { 1.0f32 };

    let mut gain_mul_lut = [[1.0f32; 256]; 3];
    for c in 0..3 {
        for g_u8 in 0..256usize {
            let g_norm = g_u8 as f32 / 255.0;
            let g_lin = if (inv_gamma[c] - 1.0).abs() < 1e-4 {
                g_norm
            } else {
                g_norm.powf(inv_gamma[c])
            };
            let log_boost = (gain_min[c] + (gain_max[c] - gain_min[c]) * g_lin) * sign;
            gain_mul_lut[c][g_u8] = log_boost.exp2();
        }
    }

    base_lin
        .par_chunks_exact_mut(3)
        .zip(gain_rgb8.par_chunks_exact(3))
        .for_each(|(px, g_px)| {
            for c in 0..3 {
                let mul = gain_mul_lut[c][g_px[c] as usize];
                px[c] = ((px[c].max(0.0) + off_sdr[c]) * mul - off_hdr[c]).max(0.0);
            }
        });
}

#[inline]
pub fn srgb_eotf(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn srgb_oetf(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn apply_orientation_rgb_f32(
    src: Vec<f32>,
    w: u32,
    h: u32,
    orientation: Orientation,
) -> (u32, u32, Vec<f32>) {
    if orientation == Orientation::NoTransforms {
        return (w, h, src);
    }
    let sw = w as usize;
    let sh = h as usize;
    let (dw_u32, dh_u32) = oriented_dimensions(w, h, orientation);
    let dw = dw_u32 as usize;
    let dh = dh_u32 as usize;
    let mut dst = vec![0.0f32; dw * dh * 3];

    dst.par_chunks_exact_mut(dw * 3)
        .enumerate()
        .for_each(|(dy, dst_row)| {
            for dx in 0..dw {
                let (sx, sy) = map_dst_to_src(dx, dy, sw, sh, dw, dh, orientation);
                let si = (sy * sw + sx) * 3;
                let di = dx * 3;
                dst_row[di] = src[si];
                dst_row[di + 1] = src[si + 1];
                dst_row[di + 2] = src[si + 2];
            }
        });
    (dw_u32, dh_u32, dst)
}

fn pack_mpes_from_linear_p3(
    dst_w: u32,
    dst_h: u32,
    linear_p3_rgb: &[f32],
    meta: PreviewMeta,
) -> Vec<u8> {
    let px_count = (dst_w as usize) * (dst_h as usize);
    let mut packet = vec![0u8; 32 + px_count * 8];
    write_mpes_header(&mut packet, dst_w, dst_h, &meta, MpesPixelFormat::Rgba16fLinearP3);

    let one_f16 = f16::from_f32(1.0).to_bits().to_le_bytes();
    packet[32..]
        .par_chunks_exact_mut(8)
        .zip(linear_p3_rgb.par_chunks_exact(3))
        .for_each(|(dst, src)| {
            let r = f16::from_f32(src[0].clamp(-2.0, 64.0)).to_bits().to_le_bytes();
            let g = f16::from_f32(src[1].clamp(-2.0, 64.0)).to_bits().to_le_bytes();
            let b = f16::from_f32(src[2].clamp(-2.0, 64.0)).to_bits().to_le_bytes();
            dst[0..2].copy_from_slice(&r);
            dst[2..4].copy_from_slice(&g);
            dst[4..6].copy_from_slice(&b);
            dst[6..8].copy_from_slice(&one_f16);
        });

    packet
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_srgb_to_linear_p3_gray_is_neutral() {
        let mut rgb = vec![0.5f32, 0.5, 0.5];
        convert_encoded_rgb_f32_to_linear_p3(&mut rgb, None);
        assert!((rgb[0] - rgb[1]).abs() < 1e-5);
        assert!((rgb[1] - rgb[2]).abs() < 1e-5);
        assert!((rgb[0] - srgb_eotf(0.5)).abs() < 1e-5);

        let rgb8 = rgb8_to_linear_p3(&[128, 128, 128], None);
        assert!((rgb8[0] - rgb8[1]).abs() < 1e-5);
        assert!((rgb8[1] - rgb8[2]).abs() < 1e-5);

        let rgb16 = rgb16_to_linear_p3(&[32768, 32768, 32768], None);
        assert!((rgb16[0] - rgb16[1]).abs() < 1e-5);
        assert!((rgb16[1] - rgb16[2]).abs() < 1e-5);
    }

    #[test]
    fn test_orientation_inverse_matches_forward() {
        // 3x2 图验证所有 8 种 EXIF 方向的逆映射与前向像素位置完全等价
        let (sw, sh) = (3usize, 2usize);
        let src: Vec<u8> = (0..(sw * sh))
            .flat_map(|i| [i as u8, (i * 10) as u8, (i * 20) as u8])
            .collect();
        let all = [
            Orientation::NoTransforms,
            Orientation::FlipHorizontal,
            Orientation::Rotate180,
            Orientation::FlipVertical,
            Orientation::Rotate90,
            Orientation::Rotate270,
            Orientation::Rotate90FlipH,
            Orientation::Rotate270FlipH,
        ];
        for ori in all {
            let (dw, dh) = oriented_dimensions(sw as u32, sh as u32, ori);
            let mut forward = vec![0u8; (dw as usize) * (dh as usize) * 3];
            for sy in 0..sh {
                for sx in 0..sw {
                    let (nx, ny) = match ori {
                        Orientation::NoTransforms => (sx, sy),
                        Orientation::FlipHorizontal => (sw - 1 - sx, sy),
                        Orientation::Rotate180 => (sw - 1 - sx, sh - 1 - sy),
                        Orientation::FlipVertical => (sx, sh - 1 - sy),
                        Orientation::Rotate90 => (sh - 1 - sy, sx),
                        Orientation::Rotate270 => (sy, sw - 1 - sx),
                        Orientation::Rotate90FlipH => (sy, sx),
                        Orientation::Rotate270FlipH => (sh - 1 - sy, sw - 1 - sx),
                    };
                    let si = (sy * sw + sx) * 3;
                    let di = (ny * (dw as usize) + nx) * 3;
                    forward[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
            let pkt = pack_rgb8_mpes(
                &src,
                sw as u32,
                sh as u32,
                ori,
                None,
                PreviewMeta {
                    orig_width: dw,
                    orig_height: dh,
                    is_native_hdr: false,
                    is_16bit: false,
                    is_flextight_3f: false,
                    has_embedded_icc: false,
                    native_hdr_stops: 0.0,
                },
            );
            for i in 0..((dw * dh) as usize) {
                assert_eq!(pkt[32 + i * 4], forward[i * 3], "ori={:?} px={}", ori, i);
                assert_eq!(pkt[32 + i * 4 + 1], forward[i * 3 + 1]);
                assert_eq!(pkt[32 + i * 4 + 2], forward[i * 3 + 2]);
                assert_eq!(pkt[32 + i * 4 + 3], 255);
            }
        }
    }

    #[test]
    fn test_mpes_v2_auto_fullres_for_sample_tiff() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_data")
            .join("000226830002.tif");
        if !path.exists() {
            return;
        }
        let full = decode_full_linear_p3(&path).expect("sample tif decode should succeed");
        // 默认 max_dim = 0（自动原生全分辨率）对 3130×2075 胶片扫描应零缩放直出原尺寸！
        let pkt_auto =
            decode_preview_mpes_fast(&path, 0).expect("auto fullres preview should succeed");
        assert_eq!(&pkt_auto[0..4], b"MPES");
        assert_eq!(u32::from_le_bytes(pkt_auto[4..8].try_into().unwrap()), MPES_VERSION);
        let w = u32::from_le_bytes(pkt_auto[8..12].try_into().unwrap());
        let h = u32::from_le_bytes(pkt_auto[12..16].try_into().unwrap());
        let orig_w = u32::from_le_bytes(pkt_auto[16..20].try_into().unwrap());
        let orig_h = u32::from_le_bytes(pkt_auto[20..24].try_into().unwrap());
        let flags = u32::from_le_bytes(pkt_auto[24..28].try_into().unwrap());
        let fmt = (flags >> PIXEL_FMT_SHIFT) & 0x7;
        assert_eq!((w, h), (full.width, full.height));
        assert_eq!((orig_w, orig_h), (full.width, full.height));
        let bpp = if fmt == 1 || fmt == 2 { 4usize } else { 8usize };
        assert_eq!(pkt_auto.len(), 32 + (w as usize) * (h as usize) * bpp);

        // 显式 max_dim = 512 仍按 Lanczos3 精确缩放
        let pkt_512 =
            decode_preview_mpes_fast(&path, 512).expect("explicit max preview should succeed");
        let w512 = u32::from_le_bytes(pkt_512[8..12].try_into().unwrap());
        let h512 = u32::from_le_bytes(pkt_512[12..16].try_into().unwrap());
        assert!(w512.max(h512) <= 512);
    }

    #[test]
    fn test_choose_target_dimensions_policy() {
        // 24MP 8-bit JPG → 100% 原分辨率
        assert_eq!(choose_target_dimensions(6000, 4000, 0, false), (6000, 4000));
        // 135 胶片 16-bit 扫描 → 100% 原分辨率
        assert_eq!(choose_target_dimensions(4800, 3200, 0, true), (4800, 3200));
        // 48MP 超大 16-bit 3F → 首屏 4096 Lanczos3，显式升级 16384 → 原分辨率
        assert_eq!(choose_target_dimensions(8000, 6000, 0, true), (4096, 3072));
        assert_eq!(choose_target_dimensions(8000, 6000, 16384, true), (8000, 6000));
    }

    #[test]
    fn test_fast_compressed_sdr_probes_on_samples() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_data");
        let jpg = dir.join("sample.jpg");
        if jpg.exists() {
            let bytes = std::fs::read(&jpg).unwrap();
            assert!(probe_fast_sdr_jpeg(&bytes), "standard sRGB sample.jpg should take compressed fast path");
        }
        let bmp = dir.join("000010.BMP");
        if bmp.exists() {
            let bytes = std::fs::read(&bmp).unwrap();
            assert!(probe_fast_sdr_bmp(&bytes), "24-bit film scan BMP should take compressed fast path");
        }
        // Display P3 ICC profile must NOT pass sRGB equivalence check
        let p3_icc = hdr_service::display_p3_icc_profile();
        assert!(!is_icc_equivalent_to_srgb(&p3_icc));
    }
}
