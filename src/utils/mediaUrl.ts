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
