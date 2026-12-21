import { convertFileSrc } from '@tauri-apps/api/core'

export const DEFAULT_THUMB_SIZE = 380

/**
 * 构建 `thumb://` 自定义协议缩略图 URL。
 * 由 WebView 原生异步二进制加载并按视口调度，彻底告别 Base64 与 IPC 事件风暴。
 */
export function buildThumbnailUrl(
  filePath: string | null | undefined,
  version?: string | number | null,
  size: number = DEFAULT_THUMB_SIZE,
): string | null {
  if (!filePath) return null
  const base = convertFileSrc(filePath, 'thumb')
  const params = new URLSearchParams({ size: String(size) })
  if (version != null && version !== '') {
    params.set('v', String(version))
  }
  return `${base}?${params.toString()}`
}

/**
 * 构建 `photo://` 自定义协议大图 URL（JPG/PNG 零拷贝原文件字节，保留 Ultra HDR Gain Map）。
 */
export function buildPhotoUrl(
  filePath: string | null | undefined,
  version?: string | number | null,
): string | null {
  if (!filePath) return null
  const base = convertFileSrc(filePath, 'photo')
  if (version != null && version !== '') {
    return `${base}?v=${encodeURIComponent(String(version))}`
  }
  return base
}

/// `0` 表示自动原生全分辨率（常规照片零降采样，仅超大图首屏 4096px Lanczos3 并按需升级）
export const DEFAULT_EDIT_SOURCE_MAX_DIM = 0

/**
 * 构建 `editsrc://` 自定义协议 URL：
 * - `allowFast = true` 且 `maxDim = 0` 时，普通 8-bit sRGB JPG/PNG/BMP 直接透传原文件压缩字节；
 * - Ultra HDR / 带自定义 ICC / 16-bit / TIF / 3F 自动返回无损 `MPES v2` 二进制包。
 */
export function buildEditSourceUrl(
  filePath: string | null | undefined,
  maxDim: number = DEFAULT_EDIT_SOURCE_MAX_DIM,
  allowFast = true,
): string | null {
  if (!filePath) return null
  const base = convertFileSrc(filePath, 'editsrc')
  const fastFlag = allowFast && Math.round(maxDim) === 0 ? '&fast=1' : ''
  return `${base}?max=${Math.round(maxDim)}${fastFlag}`
}
