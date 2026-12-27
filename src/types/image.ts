import type { ExifInfo } from './exif'

export interface ImageGroup {
  baseName: string
  jpgPath: string | null
  rawPath: string | null
  allPaths: string[]
  fileCount: number
  isHdr: boolean
  editedPaths?: string[]
  modifiedTime: string | null
  fileCreatedTime: string | null
  exifInfo: ExifInfo | null
}

export type SortField = 'name' | 'date' | 'rating'
export type SortOrder = 'asc' | 'desc'
export type GroupByMode = 'none' | 'date' | 'focal'

export interface SortOptions {
  field: SortField
  order: SortOrder
}

/// 后端 read_exif_batch 聚合事件中的单项元数据结果。
export interface ExifBatchResult {
  baseName: string
  exifInfo: ExifInfo | null
  isHdr: boolean
  error: string | null
}

/// 后端 `exif-batch-ready` 聚合事件负载。
export interface ExifBatchEvent {
  sessionId: string
  items: ExifBatchResult[]
}
