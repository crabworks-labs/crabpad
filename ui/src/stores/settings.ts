/** 编辑器设置（settingsLoaded 的 editor 子树镜像 + settingsPut 持久化源）。
 * P2 Task 5：fontFamily / fontSize / lineHeight 三档 / autosave / keys 快捷键表；
 * P3：theme 深浅主题（全局 CSS 变量 + Monaco vs/vs-dark 双侧消费）
 * / largeFileMB 大文件阈值（P3 Task 6：超过进入只读窗口模式，宿主 fileOpen 判定）。
 * 宿主 settingsPut 对 editor 子树整体替换 → 持久化必须全量发送（persistEditor）。 */

import { defineStore } from 'pinia'
import { sendSettingsPut } from '../bridge/client'
import type { AutosaveSettings, EditorSettings, KeyAction, KeyBindings } from '../bridge/protocol'
import { setLocale } from '../i18n'
import { DEFAULT_KEYS, KEY_ACTIONS, normalizeBinding } from '../keys'

/** 字号上下限（设置面板步进器同源） */
export const FONT_SIZE_MIN = 10
export const FONT_SIZE_MAX = 24
/** 行间距三档（用户偏好：仅预设，不做自由输入） */
export const LINE_HEIGHTS: readonly number[] = [1.0, 1.5, 2.0]
/** 大文件阈值上下限（MB；P3 Task 6） */
export const LARGE_FILE_MB_MIN = 1
export const LARGE_FILE_MB_MAX = 2048

/** 持久化防抖句柄（字号增减等高频调整共用，500ms 静默期后全量落盘） */
let persistTimer: number | undefined

function isAutosave(v: unknown): v is AutosaveSettings {
  return (
    typeof v === 'object' && v !== null
    && typeof (v as AutosaveSettings).enabled === 'boolean'
    && typeof (v as AutosaveSettings).intervalSec === 'number'
  )
}

function clampInt(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.floor(v)))
}

/** keys 子树逐字段合并：空串=清除合法；非法串（解析失败）保持现值；落库一律规范形 */
function mergeKeys(patch: unknown, base: KeyBindings): KeyBindings {
  const next: KeyBindings = { ...base }
  if (typeof patch !== 'object' || patch === null) return next
  const obj = patch as Record<string, unknown>
  for (const action of KEY_ACTIONS) {
    const v = obj[action]
    if (typeof v !== 'string') continue
    if (v === '') {
      next[action] = ''
      continue
    }
    const n = normalizeBinding(v)
    if (n !== null) next[action] = n
  }
  return next
}

export const useSettings = defineStore('settings', {
  state: () => ({
    editor: {
      fontFamily: 'Cascadia Mono',
      fontSize: 13,
      lineHeight: 1.0,
      theme: 'light',
      autosave: { enabled: true, intervalSec: 8 },
      keys: { ...DEFAULT_KEYS },
      autoLoadRemoteImages: false,
      largeFileMB: 32,
      locale: 'zh',
      columnMode: false,
      wordWrap: true,
      rainbowBrackets: true,
    } as Required<EditorSettings>,
  }),
  getters: {
    fontFamily(state): string {
      return state.editor.fontFamily
    },
    fontSize(state): number {
      return state.editor.fontSize
    },
    lineHeight(state): number {
      return state.editor.lineHeight
    },
    autosave(state): AutosaveSettings {
      return state.editor.autosave
    },
    keys(state): KeyBindings {
      return state.editor.keys
    },
    /** 当前生效绑定（空串 = 无快捷键）；菜单栏提示等消费 */
    keyFor(state): (action: KeyAction) => string {
      return (action: KeyAction) => state.editor.keys[action]
    },
  },
  actions: {
    /** 合并宿主下发的 editor 子树（仅认已知字段，防脏数据；缺失字段保持现值） */
    applyEditor(patch: EditorSettings): void {
      const next: Required<EditorSettings> = {
        ...this.editor,
        autosave: { ...this.editor.autosave },
        keys: { ...this.editor.keys },
      }
      if (typeof patch.fontFamily === 'string' && patch.fontFamily !== '') next.fontFamily = patch.fontFamily
      if (typeof patch.fontSize === 'number') next.fontSize = clampInt(patch.fontSize, FONT_SIZE_MIN, FONT_SIZE_MAX)
      if (typeof patch.lineHeight === 'number' && LINE_HEIGHTS.includes(patch.lineHeight)) {
        next.lineHeight = patch.lineHeight
      }
      if (patch.theme === 'light' || patch.theme === 'dark') {
        next.theme = patch.theme
      }
      if (isAutosave(patch.autosave)) {
        next.autosave = {
          enabled: patch.autosave.enabled,
          intervalSec: Math.max(1, Math.floor(patch.autosave.intervalSec)),
        }
      }
      if (patch.keys !== undefined) next.keys = mergeKeys(patch.keys, next.keys)
      if (typeof patch.autoLoadRemoteImages === 'boolean') {
        next.autoLoadRemoteImages = patch.autoLoadRemoteImages
      }
      if (typeof patch.largeFileMB === 'number') {
        next.largeFileMB = clampInt(patch.largeFileMB, LARGE_FILE_MB_MIN, LARGE_FILE_MB_MAX)
      }
      if (patch.locale === 'zh' || patch.locale === 'en') {
        next.locale = patch.locale
      }
      if (typeof patch.columnMode === 'boolean') {
        next.columnMode = patch.columnMode
      }
      if (typeof patch.wordWrap === 'boolean') {
        next.wordWrap = patch.wordWrap
      }
      if (typeof patch.rainbowBrackets === 'boolean') {
        next.rainbowBrackets = patch.rainbowBrackets
      }
      setLocale(next.locale)
      this.editor = next
    },

    /** 深拷贝载荷（settingsPut 全量发送，防宿主侧整体替换丢字段） */
    editorPayload(): EditorSettings {
      return JSON.parse(JSON.stringify(this.editor)) as EditorSettings
    },

    /** 立即持久化（取消挂起的防抖，本帧全量落盘） */
    persistEditor(): void {
      if (persistTimer !== undefined) {
        window.clearTimeout(persistTimer)
        persistTimer = undefined
      }
      sendSettingsPut(this.editorPayload())
    },

    /** 防抖持久化（500ms 静默期，字号增减等高频调整共用） */
    persistEditorSoon(): void {
      if (persistTimer !== undefined) window.clearTimeout(persistTimer)
      persistTimer = window.setTimeout(() => {
        persistTimer = undefined
        sendSettingsPut(this.editorPayload())
      }, 500)
    },

    /** 打开设置面板前冲刷挂起的防抖持久化（避免磁盘停留在旧态与快照错位） */
    flushPendingPersist(): void {
      if (persistTimer !== undefined) this.persistEditor()
    },

    /** 字号增减（视图菜单 / Ctrl+= / Ctrl+-）：钳到 10-24，有变化才防抖落盘 */
    bumpFontSize(delta: number): void {
      const next = clampInt(this.editor.fontSize + delta, FONT_SIZE_MIN, FONT_SIZE_MAX)
      if (next === this.editor.fontSize) return
      this.editor.fontSize = next
      this.persistEditorSoon()
    },

    /** P3 深浅主题切换（视图菜单「深色模式」勾选项）：App.vue/EditorHost 响应式消费，防抖落盘 */
    toggleTheme(): void {
      this.editor.theme = this.editor.theme === 'dark' ? 'light' : 'dark'
      this.persistEditorSoon()
    },

    /** P4 列模式开关（编辑菜单/IDEA 键位 Alt+Shift+Insert，键位表可改）：
     * columnSelection + 强制不换行，EditorHost 消费 */
    toggleColumnMode(): void {
      this.editor.columnMode = !this.editor.columnMode
      this.persistEditorSoon()
    },

    /** P4 自动换行开关（视图菜单/Alt+Z；列模式期间被 EditorHost 强制覆盖为 off） */
    toggleWordWrap(): void {
      this.editor.wordWrap = !this.editor.wordWrap
      this.persistEditorSoon()
    },
  },
})
