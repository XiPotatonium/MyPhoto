export interface ExifInfo {
  datetime: string | null
  gpsLatitude: number | null
  gpsLongitude: number | null
  cameraMake: string | null
  cameraModel: string | null
  lensModel: string | null
  focalLength: number | null
  focalLength35mm?: number | null
  focalPlaneCropFactor?: number | null
  filmFormat?: string | null
  filmStock?: string | null
  shutterSpeed: string | null
  aperture: number | null
  iso: number | null
  rating: number | null
  imageWidth: number | null
  imageHeight: number | null
  orientation: number | null
  fileCreatedTime: string | null
}

/// 批量写 EXIF 的请求体（与 Rust `ExifWriteRequest` 对应）。
export interface ExifWriteRequest {
  datetime?: string | null
  cameraMake?: string | null
  cameraModel?: string | null
  lensModel?: string | null
  focalLength?: number | null
  focalLength35mm?: number | null
  focalLengthCropFactor?: number | null
  filmFormat?: string | null
  filmStock?: string | null
  shutterSpeed?: string | null
  aperture?: number | null
  iso?: number | null
  gpsLatitude?: number | null
  gpsLongitude?: number | null
}

/// 批量写 EXIF 的单项结果（与 Rust `write_exif_fields_batch` 对应，携带更新后的 EXIF）。
export interface ExifWriteResult {
  filePath: string
  success: boolean
  error: string | null
  exifInfo: ExifInfo | null
}

/// 递归文件夹焦段统计进度事件负载（事件名 `folder-focal-scan-progress`）。
export interface FolderFocalScanProgress {
  scanId: string
  dirPath: string
  phase: 'discovering' | 'scanning'
  processed: number
  total: number
  foldersScanned: number
}

/// 递归统计返回的轻量压缩元数据聚合记录。
export interface FocalStatRecord {
  focalLength35mm: number | null
  focalLength: number | null
  filmFormat?: string | null
  filmStock?: string | null
  cameraMake: string | null
  cameraModel: string | null
  focalPlaneCropFactor: number | null
  count: number
}

/// 递归文件夹焦段统计结果（与 Rust `FolderFocalScanResult` 对应）。
export interface FolderFocalScanResult {
  dirPath: string
  totalPhotos: number
  directPhotoCount: number
  folderCount: number
  failedFiles: number
  minDate: string | null
  maxDate: string | null
  records: FocalStatRecord[]
  cancelled: boolean
}
