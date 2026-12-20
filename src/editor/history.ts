// 前端内存参数快照撤销/重做栈（每图最多 50 步，支持滑块拖动合并与连续微调防抖合并）。

import { cloneEditParams, type EditParams } from './types'

export interface HistoryEntry {
  label: string
  params: EditParams
  at: number
}

const MAX_HISTORY_ENTRIES = 50
const COALESCE_WINDOW_MS = 320

export class EditHistoryStack {
  private items: HistoryEntry[] = []
  private cursor = -1
  private gestureStartParams: EditParams | null = null

  reset(initialParams: EditParams, label = '初始状态'): void {
    this.items = [
      {
        label,
        params: cloneEditParams(initialParams),
        at: Date.now(),
      },
    ]
    this.cursor = 0
    this.gestureStartParams = null
  }

  get canUndo(): boolean {
    return this.cursor > 0
  }

  get canRedo(): boolean {
    return this.cursor >= 0 && this.cursor < this.items.length - 1
  }

  get entries(): readonly HistoryEntry[] {
    return this.items
  }

  get currentIndex(): number {
    return this.cursor
  }

  /// 滑块 / 曲线拖动开始时调用，避免拖动 200 帧压入 200 条历史
  beginGesture(currentParams: EditParams): void {
    if (!this.gestureStartParams) {
      this.gestureStartParams = cloneEditParams(currentParams)
    }
  }

  /// 滑块 / 曲线拖动松手时调用，若有变化则合并压入一条快照
  commitGesture(label: string, finalParams: EditParams): boolean {
    const start = this.gestureStartParams
    this.gestureStartParams = null
    if (start && JSON.stringify(start) === JSON.stringify(finalParams)) {
      return false
    }
    return this.push(label, finalParams, false)
  }

  /// 直接提交一步（例如点击按钮、旋转、吸管、预设或键盘微调）
  push(label: string, params: EditParams, allowCoalesce = true): boolean {
    const snapshot = cloneEditParams(params)
    const now = Date.now()
    const current = this.items[this.cursor]
    if (current && JSON.stringify(current.params) === JSON.stringify(snapshot)) {
      return false
    }

    // 丢弃重做分支
    if (this.cursor < this.items.length - 1) {
      this.items.splice(this.cursor + 1)
    }

    // 320ms 内同类连续微调合并覆盖栈顶
    if (
      allowCoalesce &&
      this.cursor > 0 &&
      current &&
      current.label === label &&
      now - current.at <= COALESCE_WINDOW_MS
    ) {
      this.items[this.cursor] = { label, params: snapshot, at: now }
      return true
    }

    this.items.push({ label, params: snapshot, at: now })
    if (this.items.length > MAX_HISTORY_ENTRIES) {
      this.items.shift()
    }
    this.cursor = this.items.length - 1
    return true
  }

  undo(): EditParams | null {
    if (!this.canUndo) return null
    this.cursor -= 1
    this.gestureStartParams = null
    return cloneEditParams(this.items[this.cursor].params)
  }

  redo(): EditParams | null {
    if (!this.canRedo) return null
    this.cursor += 1
    this.gestureStartParams = null
    return cloneEditParams(this.items[this.cursor].params)
  }
}
