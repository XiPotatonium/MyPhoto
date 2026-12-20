/// 后台批量任务（HDR 转换 / EXIF 写入 / 图像导出）的前端状态与事件类型。

export type TaskKind = 'hdr' | 'exif' | 'export'

export interface TaskProgress {
  id: string
  kind: TaskKind
  /// 进度浮层标题，例如「转换为 HDR」
  title: string
  processed: number
  total: number
  /// 刚处理完的文件名
  current: string | null
  failed: number
  /// 失败详情列表（有失败时浮层持久保留，供用户查看后手动关闭）
  errorDetails?: string[]
  /// 全部处理完成
  done: boolean
}

/// Rust 侧 `task-progress` 事件负载（camelCase）。
export interface TaskProgressPayload {
  taskId: string
  kind: TaskKind
  processed: number
  total: number
  current: string | null
  failed: number
}

/// 轻量应用通知（替代原生阻塞 alert，错误类通知持久保留直到手动关闭）。
export type NoticeLevel = 'info' | 'success' | 'error'

export interface AppNotice {
  id: string
  level: NoticeLevel
  title: string
  detail?: string
}
