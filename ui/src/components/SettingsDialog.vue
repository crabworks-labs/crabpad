<script setup lang="ts">
/** 设置对话框（P2 Task 5）：编辑器（字体/字号/行间距三档）实时预览 + 自动保存 + 快捷键录制
 * + 远程图片加载策略（P3 预览）。
 * 编辑即预览：draft 深度 watch → applyEditor 直写 store（EditorHost 响应式刷 Monaco）；
 * 取消 = 快照回滚；保存 = 全量 settingsPut（宿主整体替换 editor 子树）。
 * 录制：window 捕获阶段拦截（stopPropagation 防全局快捷键误触）；Esc 取消录制、
 * Backspace/Delete 清除为「无快捷键」、纯修饰键忽略继续等待、字母/数字须含 Ctrl/Alt；
 * 滚轮组合（columnSelect 列选择）另经 wheel 捕获监听录制，同样须含 Ctrl/Alt。
 * 冲突：重复绑定双方行标红 + 警示文案，存在冲突时禁用保存。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendCacheBrowse, sendCacheClean, sendCacheInfo, sendCacheSetUdf, sendPickFolder, sendPluginSetEnabled, sendPluginUninstall, sendPortableSet } from '../bridge/client'
import type { HostMessage, KeyAction, MeetingStorageMigrationSource, PluginSummaryWire } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'
import { DEFAULT_KEYS, eventToRecordableBinding, isLoneModifier, isMissingModifier, wheelEventToBinding } from '../keys'
import { FONT_SIZE_MAX, FONT_SIZE_MIN, LARGE_FILE_MB_MAX, LARGE_FILE_MB_MIN, UI_FONT_SIZE_MAX, UI_FONT_SIZE_MIN, useSettings } from '../stores/settings'
import { useMeeting } from '../meeting/store'
import { usePlugins } from '../stores/plugins'
import { useUi } from '../stores/ui'

const emit = defineEmits<{ close: [] }>()

const settings = useSettings()
const ui = useUi()
const plugins = usePlugins()
/** 会议存储迁移状态（宿主 settingsPut 自动迁移 / meetingStorageMigrate 重试共用） */
const meeting = useMeeting()
/** 启用开关/卸载在途（防连点） */
const pluginBusy = ref(false)
/** 待卸载插件 id（uninstallPlugin 记录，成功回包后 removeLocal） */
let pendingUninstallId = ''

/** 插件显示名：manifest.nameKey 命中 i18n 键取翻译，否则回退清单 name 原文 */
function pluginName(p: PluginSummaryWire): string {
  const key = pluginNameKey(p.manifest)
  return key !== null && t(key) !== key ? t(key) : p.name
}

/** manifest.nameKey 提取（清单原文为 unknown，轻量取字段） */
function pluginNameKey(manifest: unknown): string | null {
  if (typeof manifest !== 'object' || manifest === null) return null
  const k = (manifest as { nameKey?: unknown }).nameKey
  return typeof k === 'string' && k !== '' ? k : null
}

/** 贡献摘要：语言明细（别名 + 扩展名集合），如「JSON (.json .jsonc) · SQL (.sql)」；
 * 无语言贡献（纯命令/主题插件）返回空串，模板按 error 兜底 */
function contribText(manifest: unknown): string {
  if (typeof manifest !== 'object' || manifest === null) return ''
  const c = (manifest as { contributes?: { languages?: Array<{ id: string; aliases?: string[]; extensions: string[] }> } }).contributes
  if (c === undefined || !Array.isArray(c.languages)) return ''
  const items = c.languages.map((l) => {
    const alias = l.aliases?.find((a) => a.length > 0) ?? l.id
    const exts = l.extensions.map((e) => (e.startsWith('.') ? e : `.${e}`)).join(' ')
    return `${alias} (${exts})`
  })
  if (items.length === 0) return ''
  return tf('plugin.contribs', items.join(' · '))
}

/** 启用/禁用：写 settings（重启生效）→ 本地镜像刷新 */
function togglePlugin(id: string, enabled: boolean): void {
  pluginBusy.value = true
  plugins.applyEnabled(id, enabled)
  sendPluginSetEnabled(id, enabled)
}

/** 卸载：确认 → 宿主删目录 → 本地列表移除 */
async function uninstallPlugin(id: string, name: string): Promise<void> {
  const ok = await confirmBox(tf('plugin.confirmUninstall', name), { kind: 'warn' })
  if (!ok) return
  pluginBusy.value = true
  pendingUninstallId = id
  sendPluginUninstall(id)
}

/** 结果回包：成功本地镜像；失败弹窗后复位 busy */
function onPluginMsg(msg: HostMessage): void {
  if (msg.t === 'pluginSetEnabledResult') {
    pluginBusy.value = false
    if (msg.error !== undefined) void alertBox(tf('plugin.setEnabledFail', msg.error), { kind: 'error' })
  } else if (msg.t === 'pluginUninstallResult') {
    pluginBusy.value = false
    if (msg.error !== undefined) void alertBox(tf('plugin.uninstallFail', msg.error), { kind: 'error' })
    else plugins.removeLocal(pendingUninstallId)
  }
}

/** 打开瞬间的深快照（取消回滚依据；深拷贝防 live 写入污染） */
const snapshot = JSON.parse(JSON.stringify(settings.editor)) as typeof settings.editor
const draft = reactive(JSON.parse(JSON.stringify(settings.editor)) as typeof settings.editor)

/* 编辑即预览：draft → store（校验合并），EditorHost / 自动保存定时器随即生效 */
watch(
  draft,
  (d) => {
    settings.applyEditor({
      fontFamily: d.fontFamily,
      cjkFontFamily: d.cjkFontFamily,
      uiFontFamily: d.uiFontFamily,
      uiFontSize: d.uiFontSize,
      fontSize: d.fontSize,
      lineHeight: d.lineHeight,
      autosave: { ...d.autosave },
      keys: { ...d.keys },
      autoLoadRemoteImages: d.autoLoadRemoteImages,
      largeFileMB: d.largeFileMB,
      jsHeapMB: d.jsHeapMB,
      locale: d.locale,
      columnMode: d.columnMode,
      wordWrap: d.wordWrap,
      rainbowBrackets: d.rainbowBrackets,
      diagLog: d.diagLog,
      crosshair: d.crosshair,
      meetingStorageDir: d.meetingStorageDir,
      // 深拷贝 meeting（防 draft live 引用直写 store）；Partial 字段 applyEditor 逐项合并
      meeting: JSON.parse(JSON.stringify(draft.meeting ?? {})),
    })
  },
  { deep: true },
)

/* ---- 编辑器：字体 / 字号 / 行间距三档 + 界面语言 ---- */

const FONT_OPTIONS = [
  { value: 'Cascadia Mono', label: 'Cascadia Mono' },
  { value: 'Consolas', label: 'Consolas' },
  { value: 'Cascadia Code', label: 'Cascadia Code' },
  { value: 'Courier New', label: 'Courier New' },
]

/** 中文字体候选（CJK 字形回退源；ASCII 恒走上方等宽字体，此选项只影响中文字形观感） */
const CJK_FONT_OPTIONS = [
  { value: 'Microsoft YaHei', label: '微软雅黑' },
  { value: 'SimSun', label: '宋体 SimSun' },
  { value: 'SimHei', label: '黑体 SimHei' },
  { value: 'KaiTi', label: '楷体 KaiTi' },
  { value: 'FangSong', label: '仿宋 FangSong' },
]

/** 当前字体不在候选内（手改 settings.json 等）时补显一项，避免下拉空白 */
function withCurrent(options: { value: string; label: string }[], current: string): typeof options {
  if (options.some((f) => f.value === current)) return options
  return [{ value: current, label: current }, ...options]
}

const fontOptions = computed(() => withCurrent(FONT_OPTIONS, draft.fontFamily))
const cjkFontOptions = computed(() => withCurrent(CJK_FONT_OPTIONS, draft.cjkFontFamily))

/* ---- 界面字体（chrome 层：菜单/标签/状态栏/对话框，IDEA 式全局基准） ---- */

/** 界面字体候选（中文家族为主；IDEA 同款逻辑：UI 字体一体作用于全部 chrome） */
const UI_FONT_OPTIONS = [
  { value: 'Microsoft YaHei', label: '微软雅黑' },
  { value: 'SimSun', label: '宋体 SimSun' },
  { value: 'SimHei', label: '黑体 SimHei' },
  { value: 'KaiTi', label: '楷体 KaiTi' },
  { value: 'FangSong', label: '仿宋 FangSong' },
]

const uiFontOptions = computed(() => withCurrent(UI_FONT_OPTIONS, draft.uiFontFamily))

function bumpUiFontSize(delta: number): void {
  draft.uiFontSize = Math.max(UI_FONT_SIZE_MIN, Math.min(UI_FONT_SIZE_MAX, draft.uiFontSize + delta))
}

/** 输入框失焦/回车时钳位（含清空等非法输入回退） */
function clampUiFontSize(): void {
  if (!Number.isFinite(draft.uiFontSize)) draft.uiFontSize = 13
  draft.uiFontSize = Math.round(
    Math.max(UI_FONT_SIZE_MIN, Math.min(UI_FONT_SIZE_MAX, draft.uiFontSize)),
  )
}

const LINE_HEIGHT_OPTIONS = computed(() => [
  { value: 1.0, label: t('st.lh1') },
  { value: 1.2, label: t('st.lh12') },
  { value: 1.5, label: t('st.lh15') },
  { value: 2.0, label: t('st.lh2') },
])

const THEME_OPTIONS = computed(() => [
  { value: 'light' as const, label: t('st.themeLight') },
  { value: 'green' as const, label: t('st.themeGreen') },
  { value: 'dark' as const, label: t('st.themeDark') },
])

function bumpFontSize(delta: number): void {
  draft.fontSize = Math.max(FONT_SIZE_MIN, Math.min(FONT_SIZE_MAX, draft.fontSize + delta))
}

/** 输入框失焦/回车时钳位（含清空等非法输入回退） */
function clampFontSize(): void {
  if (!Number.isFinite(draft.fontSize)) draft.fontSize = 13
  draft.fontSize = Math.round(Math.max(FONT_SIZE_MIN, Math.min(FONT_SIZE_MAX, draft.fontSize)))
}

/* 大文件阈值（P3 Task 6）：MB 步进 + 钳位 */
function bumpLargeFileMB(delta: number): void {
  draft.largeFileMB = Math.max(
    LARGE_FILE_MB_MIN,
    Math.min(LARGE_FILE_MB_MAX, draft.largeFileMB + delta),
  )
}

function clampLargeFileMB(): void {
  if (!Number.isFinite(draft.largeFileMB)) draft.largeFileMB = 32
  draft.largeFileMB = Math.round(
    Math.max(LARGE_FILE_MB_MIN, Math.min(LARGE_FILE_MB_MAX, draft.largeFileMB)),
  )
}

/* JS 堆上限（内存上限）：0 = 不限，256-4096 步进钳位 */
function bumpJsHeapMB(delta: number): void {
  const cur = draft.jsHeapMB === 0 ? 1024 : draft.jsHeapMB
  const next = cur + delta * 128
  draft.jsHeapMB = next < 256 ? 0 : Math.min(4096, Math.max(256, next))
}

function clampJsHeapMB(): void {
  if (!Number.isFinite(draft.jsHeapMB) || draft.jsHeapMB < 0) draft.jsHeapMB = 1024
  const v = Math.round(draft.jsHeapMB)
  draft.jsHeapMB = v === 0 ? 0 : Math.max(256, Math.min(4096, v))
}

/* ---- 自动保存 ---- */

const AUTOSAVE_INTERVAL_MIN = 3
const AUTOSAVE_INTERVAL_MAX = 60

function bumpInterval(delta: number): void {
  draft.autosave.intervalSec = Math.max(
    AUTOSAVE_INTERVAL_MIN,
    Math.min(AUTOSAVE_INTERVAL_MAX, draft.autosave.intervalSec + delta),
  )
}

function clampInterval(): void {
  if (!Number.isFinite(draft.autosave.intervalSec)) draft.autosave.intervalSec = 8
  draft.autosave.intervalSec = Math.round(
    Math.max(AUTOSAVE_INTERVAL_MIN, Math.min(AUTOSAVE_INTERVAL_MAX, draft.autosave.intervalSec)),
  )
}

/* ---- 快捷键：录制 / 冲突 / 恢复默认 ---- */

const KEY_ROWS = computed<readonly { action: KeyAction; label: string }[]>(() => [
  { action: 'save', label: t('key.save') },
  { action: 'saveAs', label: t('key.saveAs') },
  { action: 'open', label: t('key.open') },
  { action: 'newFile', label: t('key.newFile') },
  { action: 'find', label: t('key.find') },
  { action: 'searchFiles', label: t('key.searchFiles') },
  { action: 'preview', label: t('key.preview') },
  { action: 'formatDocument', label: t('key.formatDocument') },
  { action: 'moveLineUp', label: t('key.moveLineUp') },
  { action: 'moveLineDown', label: t('key.moveLineDown') },
  { action: 'copyLine', label: t('key.copyLine') },
  { action: 'deleteLine', label: t('key.deleteLine') },
  { action: 'lineComment', label: t('key.lineComment') },
  { action: 'blockComment', label: t('key.blockComment') },
  { action: 'upper', label: t('key.upper') },
  { action: 'lower', label: t('key.lower') },
  { action: 'titlecase', label: t('key.titlecase') },
  { action: 'sortAsc', label: t('key.sortAsc') },
  { action: 'sortDesc', label: t('key.sortDesc') },
  { action: 'dedup', label: t('key.dedup') },
  { action: 'rmEmpty', label: t('key.rmEmpty') },
  { action: 'transpose', label: t('key.transpose') },
  { action: 'columnMode', label: t('key.columnMode') },
  { action: 'columnSelect', label: t('key.columnSelect') },
  { action: 'wordWrap', label: t('key.wordWrap') },
])

/** 正在录制的动作（null = 无） */
const recordingAction = ref<KeyAction | null>(null)
/** 录制提示文案（被拒原因替换展示） */
const recordHint = ref(t('key.recordHint'))

function resetRecordHint(): void {
  recordHint.value = t('key.recordHint')
}

function startRecord(action: KeyAction): void {
  recordingAction.value = action
  resetModTrack() // 新录制会话清零（已按修饰由快照兜底）
  resetRecordHint()
}

function resetKey(action: KeyAction): void {
  draft.keys[action] = DEFAULT_KEYS[action]
  if (recordingAction.value === action) recordingAction.value = null
}

function resetAllKeys(): void {
  for (const action of Object.keys(DEFAULT_KEYS) as KeyAction[]) draft.keys[action] = DEFAULT_KEYS[action]
  recordingAction.value = null
}

/** 冲突集合：非空绑定串出现 ≥2 次的行（面板可编辑动作范围内） */
const conflictBindings = computed(() => {
  const counts = new Map<string, number>()
  for (const row of KEY_ROWS.value) {
    const b = draft.keys[row.action]
    if (b !== '') counts.set(b, (counts.get(b) ?? 0) + 1)
  }
  const dup = new Set<string>()
  for (const [b, n] of counts) if (n > 1) dup.add(b)
  return dup
})

function isConflict(action: KeyAction): boolean {
  const b = draft.keys[action]
  return b !== '' && conflictBindings.value.has(b)
}

/** 录制期修饰键按下轨迹（keydown 置位 / keyup 延迟清位）：键盘语义或系统热键会在
 * 主键事件窗口瞬时"弹起"修饰键（小键盘方向键触发 Shift 完整 keyup→主键→keydown
 * 恢复序列、Alt+Shift 撞 Windows 输入法切换热键），仅凭事件快照会录出残缺组合
 * （如 Alt+Shift+Up 录成 Alt+Up）。keyup 清位设 60ms 宽限窗：瞬时弹起序列吸收为
 * 完整修饰集，真实松手 60ms 后照常清除（松手后立刻按主键时修饰已无效，不会误录）。 */
const modTrack = { ctrl: false, alt: false, shift: false }
const modClearTimers: { ctrl: number; alt: number; shift: number } = { ctrl: 0, alt: 0, shift: 0 }

function clearModTimer(k: 'ctrl' | 'alt' | 'shift'): void {
  if (modClearTimers[k] !== 0) {
    window.clearTimeout(modClearTimers[k])
    modClearTimers[k] = 0
  }
}

function trackModKey(ev: KeyboardEvent, down: boolean): void {
  const k = ev.key === 'Control' || ev.key === 'OS' ? 'ctrl'
    : ev.key === 'Alt' ? 'alt'
    : ev.key === 'Shift' ? 'shift'
    : null
  if (k === null) return
  clearModTimer(k)
  if (down) modTrack[k] = true
  else {
    modClearTimers[k] = window.setTimeout(() => {
      modTrack[k] = false
      modClearTimers[k] = 0
    }, 60)
  }
}

function resetModTrack(): void {
  for (const k of ['ctrl', 'alt', 'shift'] as const) {
    clearModTimer(k)
    modTrack[k] = false
  }
}

function handleRecordKey(ev: KeyboardEvent): void {
  ev.preventDefault()
  if (ev.key === 'Escape') {
    recordingAction.value = null
    resetRecordHint()
    return
  }
  if (ev.key === 'Backspace' || ev.key === 'Delete') {
    draft.keys[recordingAction.value as KeyAction] = '' // 清除 = 无快捷键
    recordingAction.value = null
    resetRecordHint()
    return
  }
  const binding = eventToRecordableBinding(ev, modTrack)
  if (binding === null) {
    // 纯修饰键静默等待；被拒原因按主键类别组词（i18n）
    if (!isLoneModifier(ev)) {
      recordHint.value = isMissingModifier(ev) ? t('key.rejectMod') : t('key.rejectKey')
    }
    return
  }
  draft.keys[recordingAction.value as KeyAction] = binding
  recordingAction.value = null
  resetRecordHint()
}

/** 对话框级按键：录制优先；非录制期 Esc = 取消回滚。
 * 捕获阶段 + stopPropagation 阻断 App.vue 全局快捷键（模态期间不触发保存/格式化等） */
function onDialogKeydown(ev: KeyboardEvent): void {
  ev.stopPropagation()
  trackModKey(ev, true)
  if (recordingAction.value !== null) {
    handleRecordKey(ev)
    return
  }
  if (ev.key === 'Escape') {
    ev.preventDefault()
    cancel()
  }
}

/** 修饰键释放跟踪（与 onDialogKeydown 的置位配对；对话框常驻监听，非录制期也维护轨迹） */
function onDialogKeyup(ev: KeyboardEvent): void {
  trackModKey(ev, false)
}

/** 录制期滚轮组合（columnSelect 专用）：修饰快照 + Wheel 组成绑定，无 Ctrl/Alt 拒收
 * （裸滚轮 / Shift+滚轮会劫持正常滚动）。滚轮事件自带修饰快照，无需 modTrack。
 * 非录制期原样放行（面板滚动不受扰）。 */
function onDialogWheel(ev: WheelEvent): void {
  if (recordingAction.value === null) return
  ev.preventDefault()
  ev.stopPropagation()
  const binding = wheelEventToBinding(ev)
  if (binding === null) {
    recordHint.value = t('key.rejectMod')
    return
  }
  draft.keys[recordingAction.value] = binding
  recordingAction.value = null
  resetRecordHint()
}

/* ---- 存储区（P3 Task 7）：缓存位置 / 占用统计 / 便携模式（宿主桥即时生效，重启应用） ---- */

/** 设置值 udfPath（null = 默认）；picked 后乐观更新为新选路径 */
const cacheUdf = ref<string | null>(null)
/** null = 统计中；-1 = 未知（超 5 万文件） */
const cacheSize = ref<number | null>(null)
const cachePortable = ref(false)
/** 有缓存相关变更待重启（cacheInfoResult.restartNeeded 或本地操作后置位） */
const cacheRestart = ref(false)
/** 桥操作互斥（浏览对话框期间防重复点击） */
const cacheBusy = ref(false)

/** sizeBytes 人性化（B/KB/MB/GB，1 位小数；-1 = 未知） */
function humanSize(n: number): string {
  if (n < 0) return t('st.unknown')
  if (n < 1024) return `${n} B`
  const units = ['KB', 'MB', 'GB', 'TB']
  let v = n / 1024
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(1)} ${units[i]}`
}

const cacheSizeText = computed(() => (cacheSize.value === null ? t('st.statting') : humanSize(cacheSize.value)))

function handleCacheMessage(msg: HostMessage): void {
  switch (msg.t) {
    case 'cacheInfoResult':
      cacheUdf.value = msg.udfPath
      cacheSize.value = msg.sizeBytes
      cachePortable.value = msg.portable
      cacheRestart.value = msg.restartNeeded
      cacheBusy.value = false
      break
    case 'cachePicked':
      // 选中即应用：cacheSetUdf → cacheSetDone；取消不动作
      if (msg.path !== null) sendCacheSetUdf(msg.path)
      else cacheBusy.value = false
      break
    case 'cacheSetDone':
      cacheBusy.value = false
      if (msg.error !== undefined) void alertBox(tf('st.cacheSetFail', msg.error), { kind: 'error' })
      else {
        cacheRestart.value = true
        void alertBox(t('st.cacheSetDone'), { kind: 'success' })
        sendCacheInfo() // 回读设置值 + 体积
      }
      break
    case 'cacheCleanScheduled':
      void alertBox(t('st.cleanScheduled'), { kind: 'success' })
      break
    case 'portableSetDone':
      cacheBusy.value = false
      if (msg.error !== undefined) void alertBox(tf('st.portableFail', msg.error), { kind: 'error' })
      else {
        cachePortable.value = !cachePortable.value
        cacheRestart.value = true
        void alertBox(t('st.portableDone'), { kind: 'success' })
        sendCacheInfo()
      }
      break
  }
}

function refreshCache(): void {
  cacheSize.value = null
  sendCacheInfo()
}

function browseCache(): void {
  if (cacheBusy.value) return
  cacheBusy.value = true
  sendCacheBrowse()
}

async function cleanCache(): Promise<void> {
  if (await confirmBox(t('st.cleanConfirm'), { kind: 'warn', danger: true })) {
    sendCacheClean()
  }
}

function togglePortable(): void {
  if (cacheBusy.value) return
  cacheBusy.value = true
  sendPortableSet(!cachePortable.value)
}

/* ---- 会议存储目录（M1）：pickFolder 原生对话框选择，选中只改草稿、保存才落盘 ---- */

/** folderPicked 仅在本次对话框发起期间接受（广播消息，防与查找面板串扰） */
let meetingPicking = false

function browseMeetingDir(): void {
  if (meetingPicking) return
  meetingPicking = true
  sendPickFolder()
}

/* ---- 本地语音转文字（whisper.cpp 子进程，随会议模式启停） ---- */

function ensureLocal(): { enabled: boolean; exe: string; model: string; port: number } {
  if (draft.meeting.local === undefined) {
    draft.meeting.local = { enabled: true, exe: '', model: '', port: 18930 }
  }
  return draft.meeting.local
}

/** 内置引擎状态（宿主 meetingStatusResult.localEngine 对账，null = 旧宿主未上报） */
const localEngineStatus = computed(() => meeting.localEngine)

function toggleLocalAsr(): void {
  ensureLocal().enabled = !ensureLocal().enabled
}

function setLocalAsrPort(v: string): void {
  const n = Math.floor(Number(v))
  ensureLocal().port = Number.isFinite(n) && n > 0 && n < 65536 ? n : 18930
}

/** 重置回默认（数据目录\meetings）：清空草稿字段 */
function resetMeetingDir(): void {
  draft.meetingStorageDir = ''
}

function handleMeetingPick(msg: HostMessage): void {
  if (msg.t !== 'folderPicked') return
  meetingPicking = false
  // null = 用户取消，静默
  if (msg.path !== null) draft.meetingStorageDir = msg.path
}

/* ---- 关闭语义：取消 = 快照回滚（含 Esc / 遮罩点击）；保存 = 全量持久化 ---- */

/* ---- 会议存储迁移等待（Task 6）：保存时检测到会议目录变更 → 对话框保持打开，
 * 等宿主 settingsPut 触发的迁移回包（storageMigrationSources 引用更替）后自动关闭；
 * 期间「取消」= 直接关闭（保存已生效，不再回滚目录，防回滚与已迁移磁盘态错位），
 * 宿主无回包（旧版本/目录未实际变更）时用户仍可手动关闭 ---- */
const migrationPending = ref(false)
let migrationGen: MeetingStorageMigrationSource[] | null = null

watch(
  () => meeting.storageMigrationSources,
  (sources) => {
    if (migrationPending.value && sources !== migrationGen) closeDialog()
  },
)

function closeDialog(): void {
  migrationPending.value = false
  ui.settingsOpen = false
  emit('close')
}

function cancel(): void {
  if (!migrationPending.value) settings.applyEditor(snapshot)
  closeDialog()
}

function save(): void {
  if (conflictBindings.value.size > 0) return
  const dirChanged = draft.meetingStorageDir !== snapshot.meetingStorageDir
  settings.persistEditor()
  if (dirChanged) {
    migrationGen = meeting.storageMigrationSources
    migrationPending.value = true
    return
  }
  closeDialog()
}

onMounted(() => {
  settings.flushPendingPersist() // 冲刷字号增减等挂起的防抖落盘，保证快照与磁盘一致
  window.addEventListener('keydown', onDialogKeydown, true)
  window.addEventListener('keyup', onDialogKeyup, true)
  window.addEventListener('wheel', onDialogWheel, { capture: true, passive: false })
  sendCacheInfo() // 存储区（P3 Task 7）：打开即查缓存信息
  unsubCache = onHostMessage(handleCacheMessage)
  unsubMeetingPick = onHostMessage(handleMeetingPick)
  unsubPlugins = onHostMessage(onPluginMsg)
})

let unsubCache: (() => void) | null = null
let unsubMeetingPick: (() => void) | null = null
let unsubPlugins: (() => void) | null = null

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onDialogKeydown, true)
  window.removeEventListener('keyup', onDialogKeyup, true)
  window.removeEventListener('wheel', onDialogWheel, { capture: true })
  resetModTrack() // 清宽限窗定时器，防卸载后回调触空引用
  unsubCache?.()
  unsubCache = null
  unsubMeetingPick?.()
  unsubMeetingPick = null
  unsubPlugins?.()
  unsubPlugins = null
})
</script>

<template>
  <div class="modal-overlay" @mousedown.self="cancel()">
    <div class="modal" role="dialog" aria-label="Settings">
      <header class="modal-header">
        <h2>{{ t('st.title') }}</h2>
      </header>

      <div class="modal-body">
        <section class="settings-section">
          <h3>{{ t('st.editor') }}</h3>
          <div class="field-row">
            <label>{{ t('st.font') }}</label>
            <select v-model="draft.fontFamily">
              <option v-for="f in fontOptions" :key="f.value" :value="f.value">{{ f.label }}</option>
            </select>
          </div>
          <div class="field-row">
            <label>{{ t('st.cjkFont') }}</label>
            <select v-model="draft.cjkFontFamily">
              <option v-for="f in cjkFontOptions" :key="f.value" :value="f.value">{{ f.label }}</option>
            </select>
            <span class="hint">{{ t('st.cjkFontHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.fontSize') }}</label>
            <div class="stepper">
              <button type="button" :title="t('st.fontDec')" :disabled="draft.fontSize <= 10" @click="bumpFontSize(-1)">&#x2212;</button>
              <input
                v-model.number="draft.fontSize"
                type="number"
                min="10"
                max="24"
                @change="clampFontSize"
              />
              <button type="button" :title="t('st.fontInc')" :disabled="draft.fontSize >= 24" @click="bumpFontSize(1)">&#xFF0B;</button>
            </div>
            <span class="hint">{{ t('st.fontSizeHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.lineHeight') }}</label>
            <div class="pill-group">
              <button
                v-for="lh in LINE_HEIGHT_OPTIONS"
                :key="lh.value"
                type="button"
                class="pill"
                :class="{ active: draft.lineHeight === lh.value }"
                @click="draft.lineHeight = lh.value"
              >
                {{ lh.label }}
              </button>
            </div>
          </div>
          <div class="field-row">
            <label>{{ t('st.theme') }}</label>
            <div class="pill-group">
              <button
                v-for="th in THEME_OPTIONS"
                :key="th.value"
                type="button"
                class="pill"
                :class="{ active: draft.theme === th.value }"
                @click="draft.theme = th.value"
              >
                {{ th.label }}
              </button>
            </div>
          </div>
          <div class="field-row">
            <label>{{ t('st.uiFont') }}</label>
            <select v-model="draft.uiFontFamily">
              <option v-for="f in uiFontOptions" :key="f.value" :value="f.value">{{ f.label }}</option>
            </select>
            <span class="hint">{{ t('st.uiFontHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.uiFontSize') }}</label>
            <div class="stepper">
              <button
                type="button"
                :title="t('st.fontDec')"
                :disabled="draft.uiFontSize <= 12"
                @click="bumpUiFontSize(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.uiFontSize"
                type="number"
                min="12"
                max="16"
                @change="clampUiFontSize"
              />
              <button
                type="button"
                :title="t('st.fontInc')"
                :disabled="draft.uiFontSize >= 16"
                @click="bumpUiFontSize(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">{{ t('st.uiFontSizeHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.lang') }}</label>
            <select v-model="draft.locale">
              <option value="zh">中文</option>
              <option value="en">English</option>
            </select>
          </div>
          <div class="field-row">
            <label>{{ t('st.remoteImages') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.autoLoadRemoteImages }"
              :title="draft.autoLoadRemoteImages ? t('st.autoLoadTitle') : t('st.clickLoadTitle')"
              @click="draft.autoLoadRemoteImages = !draft.autoLoadRemoteImages"
            ></button>
            <span class="hint">{{ draft.autoLoadRemoteImages ? t('st.autoLoadOn') : t('st.autoLoadOff') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.largeThreshold') }}</label>
            <div class="stepper">
              <button
                type="button"
                :title="t('st.dec')"
                :disabled="draft.largeFileMB <= 1"
                @click="bumpLargeFileMB(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.largeFileMB"
                type="number"
                min="1"
                max="2048"
                @change="clampLargeFileMB"
              />
              <button
                type="button"
                :title="t('st.inc')"
                :disabled="draft.largeFileMB >= 2048"
                @click="bumpLargeFileMB(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">{{ t('st.largeHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.jsHeap') }}</label>
            <div class="stepper">
              <button
                type="button"
                :title="t('st.dec')"
                :disabled="draft.jsHeapMB === 0"
                @click="bumpJsHeapMB(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.jsHeapMB"
                type="number"
                min="0"
                max="4096"
                step="128"
                @change="clampJsHeapMB"
              />
              <button
                type="button"
                :title="t('st.inc')"
                :disabled="draft.jsHeapMB >= 4096"
                @click="bumpJsHeapMB(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">{{ t('st.jsHeapHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.columnMode') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.columnMode }"
              :title="draft.columnMode ? t('st.on') : t('st.off')"
              @click="draft.columnMode = !draft.columnMode"
            ></button>
            <span class="hint">{{ t('st.columnHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.wordWrap') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.wordWrap }"
              :title="draft.wordWrap ? t('st.on') : t('st.off')"
              @click="draft.wordWrap = !draft.wordWrap"
            ></button>
            <span class="hint">{{ draft.wordWrap ? t('st.on') : t('st.off') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.rainbow') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.rainbowBrackets }"
              :title="draft.rainbowBrackets ? t('st.on') : t('st.off')"
              @click="draft.rainbowBrackets = !draft.rainbowBrackets"
            ></button>
            <span class="hint">{{ t('st.rainbowHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.crosshair') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.crosshair }"
              :title="draft.crosshair ? t('st.on') : t('st.off')"
              @click="draft.crosshair = !draft.crosshair"
            ></button>
            <span class="hint">{{ t('st.crosshairHint') }}</span>
          </div>
        </section>

        <section class="settings-section">
          <h3>{{ t('st.autosave') }}</h3>
          <div class="field-row">
            <label>{{ t('st.enabled') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.autosave.enabled }"
              :title="draft.autosave.enabled ? t('st.on') : t('st.off')"
              @click="draft.autosave.enabled = !draft.autosave.enabled"
            ></button>
            <span class="hint">{{ draft.autosave.enabled ? t('st.on') : t('st.off') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.interval') }}</label>
            <div class="stepper">
              <button
                type="button"
                :title="t('st.dec')"
                :disabled="!draft.autosave.enabled || draft.autosave.intervalSec <= 3"
                @click="bumpInterval(-1)"
              >&#x2212;</button>
              <input
                v-model.number="draft.autosave.intervalSec"
                type="number"
                min="3"
                max="60"
                :disabled="!draft.autosave.enabled"
                @change="clampInterval"
              />
              <button
                type="button"
                :title="t('st.inc')"
                :disabled="!draft.autosave.enabled || draft.autosave.intervalSec >= 60"
                @click="bumpInterval(1)"
              >&#xFF0B;</button>
            </div>
            <span class="hint">{{ t('st.intervalHint') }}</span>
          </div>
        </section>

        <section class="settings-section">
          <h3>{{ t('st.storage') }}</h3>
          <div class="field-row">
            <label>{{ t('st.cacheLoc') }}</label>
            <input class="cache-path" :value="cacheUdf ?? t('st.default')" readonly :title="t('st.cacheTitle')" />
            <button type="button" class="btn" :disabled="cachePortable || cacheBusy" @click="browseCache">{{ t('common.browse') }}</button>
            <span class="hint">{{ cachePortable ? t('st.portableFixed') : t('st.cacheChange') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.cacheSize') }}</label>
            <span class="cache-size">{{ cacheSizeText }}</span>
            <button type="button" class="btn" :disabled="cacheBusy" @click="refreshCache">{{ t('st.refresh') }}</button>
            <button type="button" class="btn" :disabled="cacheBusy" @click="cleanCache">{{ t('st.clean') }}</button>
            <span class="hint">{{ t('st.cleanHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.portable') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: cachePortable }"
              :title="cachePortable ? t('st.on') : t('st.off')"
              :disabled="cacheBusy"
              @click="togglePortable"
            ></button>
            <span class="hint">{{ cachePortable ? t('st.portableOn') : t('st.portableOff') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.diagLog') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.diagLog }"
              :title="draft.diagLog ? t('st.on') : t('st.off')"
              @click="draft.diagLog = !draft.diagLog"
            ></button>
            <span class="hint">{{ t('st.diagLogHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.meetingDir') }}</label>
            <input
              class="cache-path"
              :value="draft.meetingStorageDir || t('st.default')"
              readonly
              :title="draft.meetingStorageDir || t('st.meetingDirHint')"
            />
            <button type="button" class="btn" @click="browseMeetingDir">{{ t('common.browse') }}</button>
            <button type="button" class="btn" :disabled="draft.meetingStorageDir === ''" @click="resetMeetingDir">{{ t('st.meetingDirReset') }}</button>
            <span class="hint">{{ t('st.meetingDirHint') }}</span>
          </div>
          <!-- Task 6：最近迁移结果（逐源状态/失败原因）+ 失败重试；数量 = 最近迁移报告的源目录数 -->
          <template v-if="meeting.storageMigrationBusy || migrationPending || meeting.storageMigrationSources.length > 0">
            <div class="field-row">
              <label></label>
              <span class="mig-title">{{ tf('st.migSources', meeting.storageMigrationSources.length) }}</span>
              <span v-if="migrationPending" class="hint">{{ t('st.migPendingNote') }}</span>
              <span v-else-if="meeting.storageMigrationBusy" class="hint">{{ t('st.migBusy') }}</span>
              <button
                v-if="meeting.storageMigrationRetryable && !meeting.storageMigrationBusy"
                type="button"
                class="btn"
                @click="meeting.migrateStorage()"
              >{{ t('st.migRetry') }}</button>
            </div>
            <div v-for="source in meeting.storageMigrationSources" :key="source.source" class="field-row">
              <label></label>
              <span class="mig-path" :title="source.source">{{ source.source }}</span>
              <span class="hint" :class="{ 'mig-fail': source.error !== null }">{{ source.error ?? (source.deleted ? t('st.migSourceOk') : t('st.migSourceKept')) }}</span>
            </div>
          </template>
          <p v-if="cacheRestart" class="cache-restart-note">{{ t('st.restartNote') }}</p>
        </section>

        <section class="settings-section">
          <h3>{{ t('st.meetingSection') }}</h3>
          <div class="field-row">
            <label>{{ t('st.asrUrl') }}</label>
            <input v-model="draft.meeting.asrUrl" class="cache-path" type="text" placeholder="https://…/v1" spellcheck="false" />
            <span class="hint">{{ t('st.asrUrlHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.asrKey') }}</label>
            <input v-model="draft.meeting.asrKey" class="cache-path" type="password" :placeholder="t('st.keyPlaceholder')" spellcheck="false" />
            <span class="hint">{{ t('st.keyHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.asrModel') }}</label>
            <input v-model="draft.meeting.asrModel" class="cache-path" type="text" placeholder="whisper-1" spellcheck="false" />
            <span class="hint">{{ t('st.asrModelHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.llmUrl') }}</label>
            <input v-model="draft.meeting.llmUrl" class="cache-path" type="text" placeholder="https://…/v1" spellcheck="false" />
            <span class="hint">{{ t('st.llmUrlHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.llmKey') }}</label>
            <input v-model="draft.meeting.llmKey" class="cache-path" type="password" :placeholder="t('st.keyPlaceholder')" spellcheck="false" />
            <span class="hint">{{ t('st.keyHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.llmModel') }}</label>
            <input v-model="draft.meeting.llmModel" class="cache-path" type="text" :placeholder="t('st.llmModelPlaceholder')" spellcheck="false" />
            <span class="hint">{{ t('st.llmModelHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.speaker') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.meeting.speaker }"
              :title="draft.meeting.speaker ? t('st.on') : t('st.off')"
              @click="draft.meeting.speaker = !draft.meeting.speaker"
            ></button>
            <span class="hint">{{ t('st.speakerHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.asrFormat') }}</label>
            <select v-model="draft.meeting.asrFormat" class="cache-path">
              <option value="openai-audio">openai-audio</option>
              <option value="paraformer">paraformer</option>
              <option value="volc">volc</option>
            </select>
            <span class="hint">{{ t('st.asrFormatHint') }}</span>
          </div>
          <h3 class="mm-sub">{{ t('st.localAsr') }}</h3>
          <div class="field-row">
            <label>{{ t('st.localAsrEnable') }}</label>
            <button
              type="button"
              class="toggle"
              :class="{ on: draft.meeting.local?.enabled }"
              :title="draft.meeting.local?.enabled ? t('st.on') : t('st.off')"
              @click="toggleLocalAsr()"
            ></button>
            <span class="hint">{{ t('st.localAsrEnableHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.localAsrStatus') }}</label>
            <span
              class="hint"
              :class="{
                ok: localEngineStatus?.running,
                warn: !localEngineStatus?.running && !localEngineStatus?.bundled,
              }"
            >{{
              localEngineStatus?.running ? t('st.localAsrRunning')
              : localEngineStatus?.bundled ? t('st.localAsrBundled')
              : t('st.localAsrMissing')
            }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.localAsrExe') }}</label>
            <input v-model="draft.meeting.local!.exe" class="cache-path" type="text" placeholder="" spellcheck="false" />
            <span class="hint">{{ t('st.localAsrExeHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.localAsrModel') }}</label>
            <input v-model="draft.meeting.local!.model" class="cache-path" type="text" placeholder="" spellcheck="false" />
            <span class="hint">{{ t('st.localAsrModelHint') }}</span>
          </div>
          <div class="field-row">
            <label>{{ t('st.localAsrPort') }}</label>
            <input
              :value="draft.meeting.local?.port ?? 18930"
              class="cache-path"
              type="text"
              spellcheck="false"
              @change="setLocalAsrPort(($event.target as HTMLInputElement).value)"
            />
            <span class="hint">127.0.0.1</span>
          </div>
        </section>

        <section class="settings-section">
          <h3>{{ t('st.plugins') }}</h3>
          <div v-if="plugins.list.length === 0" class="field-row">
            <span class="hint">{{ plugins.pluginsDir === null ? t('plugin.none') : tf('plugin.noneHint', plugins.pluginsDir) }}</span>
          </div>
          <div v-for="p in plugins.list" :key="p.id" class="field-row plugin-row">
            <div class="plugin-info">
              <div class="plugin-title">
                <span class="plugin-name">{{ pluginName(p) }}</span>
                <span v-if="p.system" class="plugin-system-badge">{{ t('plugin.system') }}</span>
                <span class="plugin-version">{{ p.version }}</span>
                <span v-if="p.error !== null" class="plugin-error">{{ t('plugin.loadFail') }}</span>
              </div>
              <div v-if="p.error === null && contribText(p.manifest) !== ''" class="hint">
                {{ contribText(p.manifest) }}
              </div>
              <div v-else-if="p.error !== null" class="hint plugin-error-text" :title="p.error">{{ p.error }}</div>
            </div>
            <button
              type="button"
              class="toggle"
              :class="{ on: p.enabled }"
              :title="p.enabled ? t('st.on') : t('st.off')"
              :disabled="pluginBusy || p.error !== null"
              @click="togglePlugin(p.id, !p.enabled)"
            ></button>
            <button v-if="!p.system" type="button" class="btn" :disabled="pluginBusy" @click="uninstallPlugin(p.id, p.name)">{{ t('plugin.uninstall') }}</button>
          </div>
          <div class="field-row">
            <label>{{ t('plugin.dirLabel') }}</label>
            <span class="hint">{{ plugins.pluginsDir ?? '-' }}</span>
            <span class="hint">{{ t('plugin.restartHint') }}</span>
          </div>
        </section>

        <section class="settings-section">
          <div class="section-head">
            <h3>{{ t('st.keys') }}</h3>
            <button type="button" class="btn link" @click="resetAllKeys">{{ t('st.resetAllKeys') }}</button>
          </div>
          <div
            v-for="row in KEY_ROWS"
            :key="row.action"
            class="key-row"
            :class="{ conflict: isConflict(row.action) }"
          >
            <span class="key-name">{{ row.label }}</span>
            <span v-if="recordingAction === row.action" class="keycap recording">{{ recordHint }}</span>
            <span v-else-if="draft.keys[row.action] === ''" class="keycap none">{{ t('st.noKey') }}</span>
            <span v-else class="keycap">{{ draft.keys[row.action] }}</span>
            <button
              type="button"
              class="btn"
              :disabled="recordingAction !== null && recordingAction !== row.action"
              @click="startRecord(row.action)"
            >
              {{ recordingAction === row.action ? t('st.recording') : t('st.modify') }}
            </button>
            <button type="button" class="btn" :disabled="recordingAction !== null" @click="resetKey(row.action)">
              {{ t('st.reset') }}
            </button>
            <span v-if="isConflict(row.action)" class="conflict-warn">{{ t('st.conflict') }}</span>
          </div>
          <p v-if="conflictBindings.size > 0" class="keys-conflict-banner">{{ t('st.conflictBanner') }}</p>
        </section>
      </div>

      <footer class="modal-footer">
        <button type="button" class="btn" @click="cancel()">{{ t('common.cancel') }}</button>
        <button
          type="button"
          class="btn primary"
          :disabled="conflictBindings.size > 0"
          :title="conflictBindings.size > 0 ? t('st.conflictTitle') : undefined"
          @click="save()"
        >
          {{ t('common.save') }}
        </button>
      </footer>
    </div>
  </div>
</template>
