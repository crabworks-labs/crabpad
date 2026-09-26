/** 编辑器设置（settingsLoaded 的 editor 子树镜像 + settingsPut 持久化源）。
 * P2 Task 5：fontFamily / fontSize / lineHeight 三档 / autosave / keys 快捷键表；
 * P3：theme 深浅主题（全局 CSS 变量 + Monaco vs/vs-dark 双侧消费）
 * / largeFileMB 大文件阈值（P3 Task 6：超过进入只读窗口模式，宿主 fileOpen 判定）。
 * 宿主 settingsPut 对 editor 子树整体替换 → 持久化必须全量发送（persistEditor）。 */

import { defineStore } from 'pinia'
import { sendSettingsPut } from '../bridge/client'
import type { AutosaveSettings, EditorSettings, KeyAction, KeyBindings, LocalAsrSettings, MeetingSettings, Participant, ThemeName } from '../bridge/protocol'
import { setLocale } from '../i18n'
import { DEFAULT_KEYS, KEY_ACTIONS, normalizeBinding } from '../keys'

/** 字号上下限（设置面板步进器同源） */
export const FONT_SIZE_MIN = 10
export const FONT_SIZE_MAX = 24
/** 界面字号上下限（chrome 层布局敏感，范围收窄） */
export const UI_FONT_SIZE_MIN = 12
export const UI_FONT_SIZE_MAX = 16
/** 行间距四档（1.2 对齐 IDE 常用观感；用户偏好：仅预设，不做自由输入） */
export const LINE_HEIGHTS: readonly number[] = [1.0, 1.2, 1.5, 2.0]

/** 中文字体 英文家族名 → 中文家族名 映射（家族名在中文系统注册为本地化中文名，
 * 英文系统为英文名——栈内双名携带保证两种系统语言下 Chromium 都能命中） */
const CJK_FAMILY_ALIAS: Record<string, string> = {
  'Microsoft YaHei': '微软雅黑',
  SimSun: '宋体',
  SimHei: '黑体',
  KaiTi: '楷体',
  FangSong: '仿宋',
}

/** 设置值 → 字体栈可用的 CJK 族名（英文名, 中文名；未知值原样透传兜底） */
export function cjkFamilyCss(value: string): string {
  const cn = CJK_FAMILY_ALIAS[value]
  return cn === undefined ? value : `${value}, '${cn}'`
}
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

/** meeting 子树缺省值（asrModel 有业界惯用缺省 whisper-1；LLM 无缺省须显式填） */
export const MEETING_DEFAULTS: Required<MeetingSettings> = {
  asrUrl: '',
  asrKey: '',
  asrFormat: 'openai-audio',
  asrModel: 'whisper-1',
  llmUrl: '',
  llmKey: '',
  llmModel: '',
  speaker: true,
  participantHistory: [],
  local: { enabled: true, exe: '', model: '', port: 18930 },
}

/** meeting 子树逐字段合并：字符串字段仅认 string（空串合法——清空即未配置），
 * speaker 仅认 boolean；非法类型保持现值不静默改写 */
function mergeMeeting(patch: unknown, base: Required<MeetingSettings>): Required<MeetingSettings> {
  if (typeof patch !== 'object' || patch === null) return base
  const p = patch as Record<string, unknown>
  const str = (v: unknown, cur: string): string => (typeof v === 'string' ? v : cur)
  const history = Array.isArray(p.participantHistory)
    ? p.participantHistory.flatMap((v): Participant[] => {
        if (typeof v === 'string' && v.trim() !== '') {
          return [{ name: v.trim(), organization: '', title: '', contact: '' }]
        }
        if (typeof v !== 'object' || v === null) return []
        const profile = v as Record<string, unknown>
        if (typeof profile.name !== 'string' || profile.name.trim() === '') return []
        return [{
          name: profile.name.trim(),
          organization: typeof profile.organization === 'string' ? profile.organization : '',
          title: typeof profile.title === 'string' ? profile.title : '',
          contact: typeof profile.contact === 'string' ? profile.contact : '',
        }]
      }).filter((profile, index, all) => all.findIndex((item) => item.name === profile.name) === index).slice(0, 50)
    : base.participantHistory
  const l = (p.local ?? {}) as Record<string, unknown>
  const lp = base.local
  const local = {
    enabled: typeof l.enabled === 'boolean' ? l.enabled : lp.enabled,
    exe: str(l.exe, lp.exe),
    model: str(l.model, lp.model),
    port: typeof l.port === 'number' && Number.isFinite(l.port) && l.port > 0 && l.port < 65536
      ? Math.floor(l.port)
      : lp.port,
  } satisfies Required<LocalAsrSettings>
  return {
    asrUrl: str(p.asrUrl, base.asrUrl),
    asrKey: str(p.asrKey, base.asrKey),
    asrFormat: str(p.asrFormat, base.asrFormat),
    asrModel: str(p.asrModel, base.asrModel),
    llmUrl: str(p.llmUrl, base.llmUrl),
    llmKey: str(p.llmKey, base.llmKey),
    llmModel: str(p.llmModel, base.llmModel),
    speaker: typeof p.speaker === 'boolean' ? p.speaker : base.speaker,
    participantHistory: history,
    local,
  }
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

/** 编辑器状态（meeting 子树按 Required 语义持有——缺省由 MEETING_DEFAULTS 兜底） */
type EditorState = Omit<Required<EditorSettings>, 'meeting'> & { meeting: Required<MeetingSettings> }

export const useSettings = defineStore('settings', {
  state: () => ({
    editor: {
      /** 默认 Consolas：字形纤细、单元格内留白多（字间距/空格观感舒展，
       * 对齐 IDE 习惯）；Cascadia Mono 为终端设计、字面宽显拥挤，仍可选 */
      fontFamily: 'Consolas',
      /** 中文字体（CJK 字形回退源，可感知切换：黑体/宋体/楷体等；ASCII 恒走等宽字体） */
      cjkFontFamily: 'Microsoft YaHei',
      /** 界面字体（chrome 层：菜单/标签/状态栏/对话框，CSS 变量 --ui-font 驱动） */
      uiFontFamily: 'Microsoft YaHei',
      /** 界面字号（chrome 层，12-16 钳位；布局对字号敏感不开放更大范围） */
      uiFontSize: 13,
      fontSize: 13,
      lineHeight: 1.2,
      theme: 'light',
      autosave: { enabled: true, intervalSec: 8 },
      keys: { ...DEFAULT_KEYS },
      autoLoadRemoteImages: false,
      largeFileMB: 32,
      /** JS 堆上限 MB（webhost 启动参数 --max-old-space-size；0 = 不限。重启生效） */
      jsHeapMB: 1024,
      locale: 'zh',
      columnMode: false,
      wordWrap: true,
      rainbowBrackets: true,
      /** 诊断日志（宿主 diag.log 写盘门控，默认关；排查问题时由设置面板开启） */
      diagLog: false,
      /** 低内存模式（宿主启动追加 --disable-gpu 禁 GPU 合成，空闲省 ~60MB；
       * 滚动改软件光栅。重启生效） */
      lowMemory: false,
      /** 鼠标悬停十字阴影（横向整行 + 纵向鼠标所在列字符格；默认开） */
      crosshair: true,
      /** 插件主题 id（P-C：'' = 无插件主题；View 菜单「插件主题」子菜单选择） */
      pluginTheme: '',
      /** 会议存储目录（M1：空 = 数据根\meetings；宿主每次建会读取，改后即生效） */
      meetingStorageDir: '',
      /** 会议服务配置（M3：ASR/LLM 地址与密钥、模板、说话人开关；settingsPut 全量透传） */
      meeting: { ...MEETING_DEFAULTS },
    } as Required<EditorSettings>,
  }),
  getters: {
    /** meeting 子树（Required 视图；state 缺字段以缺省兜底） */
    meeting(state): Required<MeetingSettings> {
      return { ...MEETING_DEFAULTS, ...state.editor.meeting, local: { ...MEETING_DEFAULTS.local, ...state.editor.meeting?.local } }
    },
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
      const next: EditorState = {
        ...this.editor,
        autosave: { ...this.editor.autosave },
        keys: { ...this.editor.keys },
        meeting: {
          ...MEETING_DEFAULTS,
          ...this.editor.meeting,
          local: { ...MEETING_DEFAULTS.local, ...this.editor.meeting?.local },
        },
      }
      if (typeof patch.fontFamily === 'string' && patch.fontFamily !== '') next.fontFamily = patch.fontFamily
      if (typeof patch.cjkFontFamily === 'string' && patch.cjkFontFamily !== '') {
        next.cjkFontFamily = patch.cjkFontFamily
      }
      if (typeof patch.uiFontFamily === 'string' && patch.uiFontFamily !== '') {
        next.uiFontFamily = patch.uiFontFamily
      }
      if (typeof patch.uiFontSize === 'number') {
        next.uiFontSize = clampInt(patch.uiFontSize, UI_FONT_SIZE_MIN, UI_FONT_SIZE_MAX)
      }
      if (typeof patch.fontSize === 'number') next.fontSize = clampInt(patch.fontSize, FONT_SIZE_MIN, FONT_SIZE_MAX)
      if (typeof patch.lineHeight === 'number' && LINE_HEIGHTS.includes(patch.lineHeight)) {
        next.lineHeight = patch.lineHeight
      }
      if (patch.theme === 'light' || patch.theme === 'dark' || patch.theme === 'green') {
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
      if (typeof patch.jsHeapMB === 'number') {
        // 0 = 不限；上限 4096 防误填天文数字
        const v = Math.round(patch.jsHeapMB)
        next.jsHeapMB = v === 0 ? 0 : Math.max(256, Math.min(4096, v))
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
      if (typeof patch.diagLog === 'boolean') {
        next.diagLog = patch.diagLog
      }
      if (typeof patch.lowMemory === 'boolean') {
        next.lowMemory = patch.lowMemory
      }
      if (typeof patch.crosshair === 'boolean') {
        next.crosshair = patch.crosshair
      }
      if (typeof patch.pluginTheme === 'string') {
        next.pluginTheme = patch.pluginTheme
      }
      if (typeof patch.meetingStorageDir === 'string') {
        next.meetingStorageDir = patch.meetingStorageDir
      }
      if (patch.meeting !== undefined) {
        next.meeting = mergeMeeting(patch.meeting, next.meeting)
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

    /** 主题设定（视图菜单「主题」子菜单/设置面板三选一）：App.vue/EditorHost 响应式消费，防抖落盘 */
    setTheme(theme: ThemeName): void {
      this.editor.theme = theme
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
