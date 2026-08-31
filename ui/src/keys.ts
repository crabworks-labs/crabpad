/**
 * 快捷键绑定串编解码 + 事件匹配（P2 Task 5）。
 * 格式："Ctrl+Alt+Shift+KEY"，修饰序固定 Ctrl→Alt→Shift；KEY ∈ 单字母/数字/F1-F12，
 * 另外匹配侧支持 ","（默认设置键位 Ctrl+, 用；录制侧不接受标点）。
 * 空串 = 无快捷键（永不匹配）。Ctrl 兼容 metaKey（Cmd 语义归一）。
 */

import type { KeyAction, KeyBindings } from './bridge/protocol'

/** 全部可自定义动作（与设置面板表格、App.vue 分发表对应） */
export const KEY_ACTIONS: readonly KeyAction[] = [
  'save', 'saveAs', 'open', 'find', 'searchFiles', 'formatJson', 'formatSql', 'formatMd', 'settings', 'preview',
  'columnMode', 'wordWrap',
]

/** 快捷键默认表（设置面板「恢复默认」与 store 初值同源） */
export const DEFAULT_KEYS: Readonly<KeyBindings> = {
  save: 'Ctrl+S',
  saveAs: 'Ctrl+Shift+S',
  open: 'Ctrl+O',
  find: 'Ctrl+F',
  searchFiles: 'Ctrl+Shift+F',
  formatJson: 'Ctrl+Alt+J',
  formatSql: 'Ctrl+Alt+S',
  formatMd: 'Ctrl+Alt+M',
  settings: 'Ctrl+,',
  preview: 'Ctrl+Shift+V',
  columnMode: 'Alt+C',
  wordWrap: 'Alt+Z',
}

/** 可录制主键：单字母 / 数字 / F1-F12（标点仅保留给默认值匹配，不可录制） */
const RECORDABLE_KEY = /^[A-Z0-9]$|^F([1-9]|1[0-2])$/
/** 匹配主键白名单 = 可录制主键 + 逗号 */
const MATCHABLE_KEY = /^[A-Z0-9]$|^F([1-9]|1[0-2])$|^,$/

/** 绑定串 → 规范形；非法返回 null（"Ctrl+alt+j" → "Ctrl+Alt+J"） */
export function normalizeBinding(s: string): string | null {
  const parts = s.split('+').map((p) => p.trim()).filter((p) => p.length > 0)
  let ctrl = false
  let alt = false
  let shift = false
  let key = ''
  for (const p of parts) {
    const up = p.toUpperCase()
    if (up === 'CTRL' || up === 'CMD' || up === 'META' || up === 'WIN') ctrl = true
    else if (up === 'ALT') alt = true
    else if (up === 'SHIFT') shift = true
    else if (key === '') {
      if (!MATCHABLE_KEY.test(up)) return null
      key = up
    } else {
      return null // 出现第二个非修饰 token
    }
  }
  if (key === '') return null // 仅修饰键
  let out = ''
  if (ctrl) out += 'Ctrl+'
  if (alt) out += 'Alt+'
  if (shift) out += 'Shift+'
  return out + key
}

/** 事件主键（用 code 提取字母/数字，规避 Shift 变形与输入法干扰） */
function keyFromEvent(ev: KeyboardEvent): string | null {
  if (/^F([1-9]|1[0-2])$/.test(ev.key)) return ev.key
  if (ev.code.startsWith('Key') && ev.code.length === 4) return ev.code.slice(3)
  if (ev.code.startsWith('Digit') && ev.code.length === 6) return ev.code.slice(5)
  if (ev.key === ',' || ev.code === 'Comma') return ','
  return null
}

function isLoneModifier(ev: KeyboardEvent): boolean {
  return ev.key === 'Control' || ev.key === 'Shift' || ev.key === 'Alt' || ev.key === 'Meta'
}

/** 事件 → 绑定串（匹配用；含逗号） */
export function eventToBinding(ev: KeyboardEvent): string | null {
  const key = keyFromEvent(ev)
  if (key === null) return null
  let out = ''
  if (ev.ctrlKey || ev.metaKey) out += 'Ctrl+'
  if (ev.altKey) out += 'Alt+'
  if (ev.shiftKey) out += 'Shift+'
  return out + key
}

/** 事件 → 可录制绑定串；纯修饰键/标点/字母数字裸键（防吞打字）返回 null */
export function eventToRecordableBinding(ev: KeyboardEvent): string | null {
  if (isLoneModifier(ev)) return null
  const key = keyFromEvent(ev)
  if (key === null || !RECORDABLE_KEY.test(key)) return null
  // 字母/数字必须搭配 Ctrl 或 Alt（F1-F12 可裸键），否则会吞掉编辑器打字
  if (!/^F([1-9]|1[0-2])$/.test(key) && !ev.ctrlKey && !ev.metaKey && !ev.altKey) return null
  return eventToBinding(ev)
}

/** 绑定串是否命中事件（绑定串须为规范形；空串 = 无快捷键永不命中） */
export function matchesBinding(binding: string, ev: KeyboardEvent): boolean {
  if (binding === '') return false
  const b = eventToBinding(ev)
  return b !== null && b === binding
}

/** 录制被拒时的主键类别判断（文案 i18n 由调用方组词）：
 * false = 主键不可录制（非字母/数字/F1-F12）；true = 主键合法但缺 Ctrl/Alt */
export function isMissingModifier(ev: KeyboardEvent): boolean {
  const key = keyFromEvent(ev)
  return key !== null && RECORDABLE_KEY.test(key)
}

export { isLoneModifier }
