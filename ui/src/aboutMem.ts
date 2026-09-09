/** 关于对话框内存监控状态（msgbox.ts 同模式：模块级 reactive + App.vue 桥分发写入）。
 * 对话框关闭后状态保留——迟到回包无害，再次打开先显示上次值随即被轮询覆盖。 */

import { reactive } from 'vue'

/** 内存快照（字节；error 非 null = 快照整体失败，数字区显示 --） */
export interface MemSnapshotState {
  hostWS: number
  hostPriv: number
  webWS: number
  webPriv: number
  webProcCount: number
  error: string | null
}

/** 当前快照（null = 尚未收到回包，显示「读取中」占位）+ 释放按钮在途标记
 * （点击置 true，memReleaseResult 回包时复位） */
export const memState = reactive<{
  current: MemSnapshotState | null
  releaseBusy: boolean
}>({ current: null, releaseBusy: false })

/** 字节 → 展示文案（< 1 MB 取 KB 整数，否则 MB 一位小数） */
export function formatBytes(n: number): string {
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
}