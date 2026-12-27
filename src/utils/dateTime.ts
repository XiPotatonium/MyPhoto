export interface ParsedDateTime {
  year: number
  month: number // 1-12
  day: number // 1-31
  hour: number // 0-23
  minute: number // 0-59
  second: number // 0-59
}

export function daysInMonth(year: number, month: number): number {
  return new Date(year, month, 0).getDate()
}

function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

/// 宽松解析用户手动输入或 EXIF 里的日期时间字符串：
/// - 支持 `:` / `-` / `/` / `.` 分隔日期，支持单数字月日时分秒
/// - 仅输入日期（如 `2026-6-1`）时默认补齐 `12:00:00`
/// - 输入到分（如 `2026-6-1 14:30`）时默认补齐 `:00`
/// - 严格校验真实日历日期（拒绝 2 月 30 日、25 点等非法值）
export function parseFlexibleDateTime(
  raw: string | null | undefined,
  defaultHour = 12,
): ParsedDateTime | null {
  if (!raw) return null
  const trimmed = raw.trim()
  if (!trimmed) return null

  const match = trimmed.match(
    /^(\d{4})[:\-/.](\d{1,2})[:\-/.](\d{1,2})(?:[\sT]+(\d{1,2})(?::(\d{1,2})(?::(\d{1,2}))?)?)?$/,
  )
  if (!match) return null

  const year = Number(match[1])
  const month = Number(match[2])
  const day = Number(match[3])
  const hour = match[4] !== undefined ? Number(match[4]) : defaultHour
  const minute = match[5] !== undefined ? Number(match[5]) : 0
  const second = match[6] !== undefined ? Number(match[6]) : 0

  if (year < 1900 || year > 2100) return null
  if (month < 1 || month > 12) return null
  if (day < 1 || day > daysInMonth(year, month)) return null
  if (hour < 0 || hour > 23) return null
  if (minute < 0 || minute > 59) return null
  if (second < 0 || second > 59) return null

  return { year, month, day, hour, minute, second }
}

export function isValidFlexibleDateTime(raw: string): boolean {
  if (raw.trim() === '') return true
  return parseFlexibleDateTime(raw) !== null
}

/// 格式化为界面展示文本：`YYYY-MM-DD HH:MM:SS`
export function formatDisplayDateTime(dt: ParsedDateTime): string {
  return `${dt.year}-${pad2(dt.month)}-${pad2(dt.day)} ${pad2(dt.hour)}:${pad2(dt.minute)}:${pad2(dt.second)}`
}

/// 格式化为标准 EXIF 文本：`YYYY:MM:DD HH:MM:SS`
export function formatExifDateTime(dt: ParsedDateTime): string {
  return `${dt.year}:${pad2(dt.month)}:${pad2(dt.day)} ${pad2(dt.hour)}:${pad2(dt.minute)}:${pad2(dt.second)}`
}

/// 在基准日期时间上增加若干秒（自动处理跨天/跨月/跨年/闰年），返回标准 EXIF 字符串。
export function addSecondsToDateTime(
  baseRaw: string,
  deltaSeconds: number,
): ParsedDateTime | null {
  const parsed = parseFlexibleDateTime(baseRaw)
  if (!parsed) return null
  const d = new Date(
    parsed.year,
    parsed.month - 1,
    parsed.day,
    parsed.hour,
    parsed.minute,
    parsed.second + deltaSeconds,
  )
  if (Number.isNaN(d.getTime())) return null
  return {
    year: d.getFullYear(),
    month: d.getMonth() + 1,
    day: d.getDate(),
    hour: d.getHours(),
    minute: d.getMinutes(),
    second: d.getSeconds(),
  }
}

export function addSecondsToExifDateTime(baseExifDt: string, deltaSeconds: number): string {
  const next = addSecondsToDateTime(baseExifDt, deltaSeconds)
  return next ? formatExifDateTime(next) : baseExifDt
}
