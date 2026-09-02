/**
 * 快捷键绑定串编解码 + 事件匹配（P2 Task 5）。
 * 格式："Ctrl+Alt+Shift+KEY"，修饰序固定 Ctrl→Alt→Shift；KEY ∈ 单字母/数字/F1-F12/
 * 方向键 Up|Down|Left|Right/Insert/逗号/斜杠/Wheel（逗号留作自定义可用键位、斜杠用于
 * 行注释 Ctrl+/ 与块注释 Ctrl+Shift+/；其余标点不可录制）。
 * Wheel 为滚轮组合专用主键（columnSelect，默认 Alt+滚轮）：键盘事件不可产生，
 * 匹配走 wheelEventToBinding/matchesWheelBinding，录制走设置面板滚轮监听。
 * 空串 = 无快捷键（永不匹配）。Ctrl 兼容 metaKey（Cmd 语义归一）。
 */

import type { KeyAction, KeyBindings } from './bridge/protocol'

/** 全部可自定义动作（与设置面板表格、App.vue 分发表对应） */
export const KEY_ACTIONS: readonly KeyAction[] = [
  'save', 'saveAs', 'open', 'newFile', 'find', 'searchFiles', 'formatDocument', 'settings', 'preview',
  'columnMode', 'wordWrap', 'columnSelect',
  'copyLine', 'deleteLine', 'moveLineUp', 'moveLineDown',
  'lineComment', 'blockComment',
  'upper', 'lower', 'titlecase',
  'sortAsc', 'sortDesc', 'dedup', 'rmEmpty', 'transpose',
]

/** 快捷键默认表（设置面板「恢复默认」与 store 初值同源）；
 * 行操作/列模式/注释/大小写/行变换取 IDEA 默认键位（P4：复制行 Ctrl+D、删除行
 * Ctrl+Y、移动行 Alt+Shift+Up/Down、列选择 Alt+Shift+Insert、行/块注释 Ctrl+/(Ctrl+Shift)+/、
 * 大小写 Ctrl+Shift+U/L/T、行变换 Alt+Shift+S/D/R/E/T）；
 * columnSelect 默认 Alt+滚轮（修饰键+滚轮纵向列选择，EditorHost 消费） */
export const DEFAULT_KEYS: Readonly<KeyBindings> = {
  save: 'Ctrl+S',
  saveAs: 'Ctrl+Shift+S',
  open: 'Ctrl+O',
  newFile: 'Ctrl+N',
  find: 'Ctrl+F',
  searchFiles: 'Ctrl+Shift+F',
  formatDocument: 'Ctrl+Alt+L',
  settings: 'Ctrl+Alt+S',
  preview: 'Ctrl+Shift+V',
  columnMode: 'Alt+Shift+Insert',
  wordWrap: 'Alt+Z',
  columnSelect: 'Alt+Wheel',
  copyLine: 'Ctrl+D',
  deleteLine: 'Ctrl+Y',
  moveLineUp: 'Alt+Shift+Up',
  moveLineDown: 'Alt+Shift+Down',
  lineComment: 'Ctrl+/',
  blockComment: 'Ctrl+Shift+/',
  upper: 'Ctrl+Shift+U',
  lower: 'Ctrl+Shift+L',
  titlecase: 'Ctrl+Shift+T',
  sortAsc: 'Alt+Shift+S',
  sortDesc: 'Alt+Shift+D',
  dedup: 'Alt+Shift+R',
  rmEmpty: 'Alt+Shift+E',
  transpose: 'Alt+Shift+T',
}

/** 可录制主键：单字母 / 数字 / F1-F12 / 方向键 / Insert / 逗号 / 斜杠 / Wheel（其余标点不可录制） */
const RECORDABLE_KEY = /^[A-Z0-9]$|^F([1-9]|1[0-2])$|^,$|^\/$|^(Up|Down|Left|Right|Insert)$|^Wheel$/
/** 匹配主键白名单 = 可录制主键（含逗号、斜杠与 Wheel） */
const MATCHABLE_KEY = RECORDABLE_KEY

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

/** 事件主键（用 code 提取字母/数字，规避 Shift 变形与输入法干扰；
 * 方向键/Insert 的 ev.key 与 ev.code 同名，Arrow 前缀剥离归一为 Up/Down/…；
 * 斜杠 code 优先（Shift+/ 在 US 布局 key 为 '?'，物理键 code 恒为 Slash）） */
function keyFromEvent(ev: KeyboardEvent): string | null {
  if (/^F([1-9]|1[0-2])$/.test(ev.key)) return ev.key
  if (ev.code.startsWith('Key') && ev.code.length === 4) return ev.code.slice(3)
  if (ev.code.startsWith('Digit') && ev.code.length === 6) return ev.code.slice(5)
  if (ev.key === ',' || ev.code === 'Comma') return ','
  if (ev.code === 'Slash' || ev.key === '/') return '/'
  if (/^Arrow(Up|Down|Left|Right)$/.test(ev.key)) return ev.key.slice(5)
  if (ev.key === 'Insert' || ev.code === 'Insert') return 'Insert'
  return null
}

function isLoneModifier(ev: KeyboardEvent): boolean {
  return ev.key === 'Control' || ev.key === 'Shift' || ev.key === 'Alt' || ev.key === 'Meta'
}

/** 修饰键合成集：快照之外叠加录制期按下的轨迹（见 SettingsDialog 的 modTrack） */
export interface ModState {
  ctrl: boolean
  alt: boolean
  shift: boolean
}

/** 修饰位 + 主键 → 绑定串（修饰序固定 Ctrl→Alt→Shift；键盘/滚轮共用） */
function composeBinding(ctrl: boolean, alt: boolean, shift: boolean, key: string): string {
  let out = ''
  if (ctrl) out += 'Ctrl+'
  if (alt) out += 'Alt+'
  if (shift) out += 'Shift+'
  return out + key
}

/** 事件 → 绑定串（匹配用；含逗号）。mods 缺省时用事件自身快照 */
export function eventToBinding(ev: KeyboardEvent, mods?: ModState): string | null {
  const key = keyFromEvent(ev)
  if (key === null) return null
  const ctrl = ev.ctrlKey || ev.metaKey || mods?.ctrl === true
  const alt = ev.altKey || mods?.alt === true
  const shift = ev.shiftKey || mods?.shift === true
  return composeBinding(ctrl, alt, shift, key)
}

/** 事件 → 可录制绑定串；纯修饰键/标点/字母数字裸键（防吞打字）返回 null */
export function eventToRecordableBinding(ev: KeyboardEvent, mods?: ModState): string | null {
  if (isLoneModifier(ev)) return null
  const key = keyFromEvent(ev)
  if (key === null || !RECORDABLE_KEY.test(key)) return null
  const hasCtrl = ev.ctrlKey || ev.metaKey || mods?.ctrl === true
  const hasAlt = ev.altKey || mods?.alt === true
  // 字母/数字/方向键/Insert 必须搭配 Ctrl 或 Alt（F1-F12 可裸键），否则会吞掉编辑器打字/光标移动
  if (!/^F([1-9]|1[0-2])$/.test(key) && !hasCtrl && !hasAlt) return null
  return eventToBinding(ev, mods)
}

/** 绑定串是否命中事件（绑定串须为规范形；空串 = 无快捷键永不命中） */
export function matchesBinding(binding: string, ev: KeyboardEvent): boolean {
  if (binding === '') return false
  const b = eventToBinding(ev)
  return b !== null && b === binding
}

/** 滚轮事件 → 绑定串（主键固定 Wheel，修饰取事件自身快照）；
 * 无 Ctrl/Alt 返回 null——裸滚轮 / Shift+滚轮不得绑定（会劫持正常滚动与横向滚动）。
 * 值域为规范形（normalizeBinding("…+Wheel") 同型），可与键位表直存串等值比较 */
export function wheelEventToBinding(ev: WheelEvent): string | null {
  const ctrl = ev.ctrlKey || ev.metaKey
  if (!ctrl && !ev.altKey) return null
  return composeBinding(ctrl, ev.altKey, ev.shiftKey, 'Wheel')
}

/** 绑定串是否命中滚轮事件（columnSelect 消费；空串 = 无绑定永不命中） */
export function matchesWheelBinding(binding: string, ev: WheelEvent): boolean {
  if (binding === '') return false
  return wheelEventToBinding(ev) === binding
}

/** 录制被拒时的主键类别判断（文案 i18n 由调用方组词）：
 * false = 主键不可录制（非字母/数字/F1-F12）；true = 主键合法但缺 Ctrl/Alt */
export function isMissingModifier(ev: KeyboardEvent): boolean {
  const key = keyFromEvent(ev)
  return key !== null && RECORDABLE_KEY.test(key)
}

export { isLoneModifier }
