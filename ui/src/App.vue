<script setup lang="ts">
/** 主界面：标题栏（拖动/窗口控制）+ 菜单栏 + [工作区侧栏] + 标签栏 + 编辑器
 * + 状态栏 + 设置对话框 + 多条件查找面板 + 跨文件查找面板 + 运行命令对话框；
 * 全局快捷键集中于本组件且由 settings.keys 键位表驱动（查找与行操作/列模式为捕获期
 * 拦截——前者防编辑器抢 Ctrl+F，后者抢在编辑器内置 Ctrl+D/Ctrl+Y 等之前；
 * Ctrl+= / Ctrl+- 字号、Ctrl+P 打印为固定键位），桥消息接线见 onHostMessage；
 * 自动保存定时器（会话快照 + 脏文件写回）；深浅主题；P4：workspaceRoot 回包
 * 写入 ui store（侧栏随 visible 展示）、打印走 @media print 专用打印视图。
 * 组件形态（naive 批次二）：大文件角标的「编辑此区域」= `AppButton size="small"`；
 * 空态「打开/新建」= `AppButton`（2026-10-27：chrome `.main-area button*` 规则已删、
 * native-styles.tbl 已重编——主按钮吃 naive 绿，不再走 `--accent` 近黑）。
 * 留 chrome 的族：`.window-controls` 三钮（纯 SVG 字形，且随包 tbl 无
 * `n-button--circle`，像素闸门 `window_icons` 按每钮 rect 量墨迹居中，换壳即失配）。 */

import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, watchEffect } from 'vue'
import ContextMenu from './components/ContextMenu.vue'
import EditorHost from './components/EditorHost.vue'
import FindPanel from './components/FindPanel.vue'
import MenuBar from './components/MenuBar.vue'
import AboutDialog from './components/AboutDialog.vue'
import LicensesDialog from './components/LicensesDialog.vue'
import MeetingMode from './components/MeetingMode.vue'
import MessageBox from './components/MessageBox.vue'
import PreviewPane from './components/PreviewPane.vue'
import LogViewer from './components/LogViewer.vue'
import RunDialog from './components/RunDialog.vue'
import SearchInFilesPanel from './components/SearchInFilesPanel.vue'
import SettingsDialog from './components/SettingsDialog.vue'
import StatusBar from './components/StatusBar.vue'
import TabBar from './components/TabBar.vue'
import WorkspaceAliasDialog from './components/WorkspaceAliasDialog.vue'
import WorkspacePane from './components/WorkspacePane.vue'
import {
  onHostMessage,
  sendBackupSave,
  sendFileOpen,
  sendFileSave,
  sendMemInfo,
  sendRecentFiles,
  sendRecentWorkspaces,
  sendReady,
  sendSessionSave,
  sendSettingsGet,
  sendWindowDrag,
  sendWindowMax,
  sendWindowMin,
} from './bridge/client'
import type { FileOpenedMessage, KeyAction } from './bridge/protocol'
import { matchesBinding } from './keys'
import { loadEditorApi } from './editor'
import { previewKind } from './preview'
import { initPlugins } from './plugins/host'
import { executePluginCommand, pluginCommandForEvent, pluginThemeVars } from './plugins/registry'
import { t, tf } from './i18n'
import { memState } from './aboutMem'
import { alertBox, confirmBox } from './msgbox'
import RecoveryBanner from './components/RecoveryBanner.vue'
import { basename, useDocuments } from './stores/documents'
import { naiveTheme, setChromeTheme } from './components/native/useNaiveTheme'
import { AppConfigProvider, AppButton } from './components/native'
import { cjkFamilyCss, useSettings } from './stores/settings'
import { useUi } from './stores/ui'
import { STATUS_POLL_MS, useMeeting } from './meeting/store'
import { useMeetingConfig } from './stores/meetingConfig'

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()
const meeting = useMeeting()
const meetingConfig = useMeetingConfig()

/* ---- 首屏过渡遮罩（2026-10-23）：宿主在首帧上屏后阶梯投递 bootVeil.alpha；
 * alpha 归零即撤下节点（null），此后不参与解析与命中。QuickJS 的定时器是桩，
 * 淡出不能由 JS 自驱——动效的唯一驱动方是宿主线程。 ---- */
const bootAlpha = ref<number | null>(null)
/* 两段式淡出：锁标只在前半段可见（alpha 1→0.5 时已淡到 0），之后只剩
 * 与 chrome 同源的底色继续溶解——避免遮罩文字和空态引导文字在中心区
 * 长时间叠字。两个 opacity 相乘（paint 层级联），这里只管锁标自身。 */
const bootLockAlpha = computed(() =>
  bootAlpha.value === null ? 0 : Math.max(0, bootAlpha.value * 2 - 1),
)

/* ---- 启动就绪信号（两段式，2026-09-08 启动性能优化）：
 * 第一段 shellReady：Vue 挂载完成即发 —— 宿主收到即 reveal 显示窗口，
 *   用户先看到完整 chrome（标题栏/菜单/标签栏/状态栏），编辑器与插件后台继续装载；
 * 第二段 shimReady/editorReady/pluginsReady：装载落定后冲刷排队中的
 *   sessionRestore/启动文件 —— 保住 P-A 语义「标签建模时插件静态贡献已合并」。
 * 插件 main.js 注入与 loadEditorApi 的串行约束（P6 define 竞争教训）保持不变。 ---- */
const shimReady = ref(false)
const editorReady = ref(false)
const pluginsReady = ref(false)
let shellReadySent = false

function onEditorReady(): void {
  editorReady.value = true
}

watch([shimReady, editorReady, pluginsReady], ([m, e, p]) => {
  if (m && e && p) {
    flushPendingSession()
  }
})

/** 会话恢复/启动文件排队（shellReady 先于插件装载到达时缓冲，装载完成即冲刷）。
 * 启动文件走宿主 Init 直发的 fileOpened 消息（含全文），排队须缓存消息本体 */
let pendingSession: Parameters<typeof docs.restoreFromSession>[0] | null = null
let pendingFileOpened: FileOpenedMessage | null = null

function flushPendingSession(): void {
  if (pendingSession !== null) {
    void docs.restoreFromSession(pendingSession)
    pendingSession = null
  }
  if (pendingFileOpened !== null) {
    void docs.openFromHost(pendingFileOpened)
    pendingFileOpened = null
  }
}

function onDragStart(): void {
  sendWindowDrag()
}

/** 标题栏关闭：先落会话快照再关窗（菜单「退出」同走 closeAllTabsForExit）。
 * 会议进行中加守卫（P0 修复）：直接关窗灭管线丢会话，确认后才放行 */
async function requestClose(): Promise<void> {
  if (meeting.isActive) {
    const ok = await confirmBox(t('meeting.confirmWindowClose'), { kind: 'warn', danger: true })
    if (!ok) return
  }
  docs.closeAllForExit()
}

/* ---- 自动保存定时器：每间隔 tick = (a) 会话快照落盘（崩溃恢复依据）
 * (b) 脏且已有路径的标签先写崩溃备份（P3 Task 5，先于 fileSave——若在备份后
 *     写盘前崩溃，下次启动可检出 bak 新于文件并提示恢复）再 fileSave 写回；
 * 未保存标签（无路径）仅靠快照覆盖 ---- */
let autosaveTimer: number | undefined

/* ---- 会议计时秒针 + 状态兜底轮询（M1）：常驻本组件（非 MeetingMode 内部），
 * 工作台最小化到状态栏期间照常运转（设计：宿主管线自治，最小化防丢）。
 * 秒针仅在 recording 相位自增（暂停冻结），宿主回包到达即重锚（store 侧）；
 * statusResult 每 5s 对账一次收敛事件丢失/时钟漂移。 ---- */
let meetingTickTimer: number | undefined
let meetingPollCount = 0

function meetingTick(): void {
  if (meeting.phase === 'recording') meeting.localTick += 1
  meetingPollCount += 1
  // 会议模式打开即轮询（不只活动会话）：设置面板「引擎状态」行的 localEngine
  // 依赖 meetingStatusResult 对账——只在录音时轮询会让该行永远显示「未检测到」
  if ((meeting.isActive || ui.meetingModeVisible) && meetingPollCount % (STATUS_POLL_MS / 1000) === 0) {
    meeting.pollStatus()
  }
}

/** 会议模式关闭：本地 ASR 子进程随模式关闭（打开时经 ui.openMeetingMode 拉） */
function onMeetingClose(): void {
  meeting.closeMode()
  ui.closeMeetingMode()
}

function restartMeetingTick(): void {
  if (meetingTickTimer === undefined) {
    meetingTickTimer = window.setInterval(meetingTick, 1000)
  }
}

function autosaveTick(): void {
  const payload = docs.toSessionPayload()
  sendSessionSave(payload.tabs, payload.active)
  const dirtyTabs = payload.tabs.filter((t) => t.dirty && t.path !== null
    && !(ui.logViewActive && ui.logPaths.includes(t.path)))
  if (dirtyTabs.length > 0) {
    sendBackupSave(dirtyTabs.map((t) => ({ path: t.path as string, text: t.text })))
  }
  for (const t of dirtyTabs) {
    sendFileSave(t.path as string, t.text, t.encoding !== '' ? t.encoding : undefined, undefined, t.bom)
  }
}

function restartAutosave(): void {
  if (autosaveTimer !== undefined) window.clearInterval(autosaveTimer)
  autosaveTimer = settings.autosave.enabled
    ? window.setInterval(autosaveTick, settings.autosave.intervalSec * 1000)
    : undefined
}

watch(() => settings.autosave, restartAutosave, { deep: true })

/* P3 深浅主题：theme → <html data-theme>（styles.css 深色变量组按此选择器生效，
 * 全部组件走 CSS 变量自动继承；编辑器着色由宿主 settingsPut 后的渲染层应用）。
 * 同一处再播种 naive 主题源：naive 组件的配色来自 inline `--n-*`（JS 算，不走
 * chrome CSS 变量），不同步播种就会在深色壳里画出一身白底。 */
watchEffect(() => {
  document.documentElement.dataset.theme = settings.editor.theme
  setChromeTheme(settings.editor.theme)
})

/* P-C-2 插件主题：pluginTheme → 注入/移除 <style id="plugin-theme-style">（chrome
 * CSS 变量覆盖层，作用于 :root[data-theme]——叠加在当前深/浅底座之上；主题卸载
 * 或清空选择时整段移除）。registry 的 pluginThemes 装载晚于启动，响应式追到 */
watchEffect(() => {
  const id = settings.editor.pluginTheme
  let el = document.getElementById('plugin-theme-style') as HTMLStyleElement | null
  if (id === '' || id === undefined) {
    el?.remove()
    return
  }
  const vars = pluginThemeVars(id)
  if (vars === null) {
    el?.remove()
    return
  }
  if (el === null) {
    el = document.createElement('style')
    el.id = 'plugin-theme-style'
    document.head.appendChild(el)
  }
  el.textContent = `:root[data-theme] { ${Object.entries(vars).map(([k, v]) => `${k}: ${v};`).join(' ')} }`
})

/* P4 界面字体（chrome 层，IDEA 式全局基准）：--ui-font / --ui-font-size 写入 <html>
 * 内联 style，styles.css 全部 chrome 字号以 var() 相对推导（次级文字 -1/-2px 档），
 * 控件高度 min-height 兜底防字号变大挤压。中文字体双名（英文+中文名）兼容中英文系统。 */
watchEffect(() => {
  const root = document.documentElement.style
  root.setProperty('--ui-font', cjkFamilyCss(settings.editor.uiFontFamily) + ", 'Segoe UI', sans-serif")
  root.setProperty('--ui-font-size', `${settings.editor.uiFontSize}px`)
})

/** 无 path = 宿主弹系统打开对话框 */
function openFile(): void {
  sendFileOpen()
}

/** P3/P4：预览分屏条件 = 开关开启 && 当前标签有预览种类（Markdown/SVG；
 * 无预览标签下开关状态保留，切回即恢复分屏） */
const previewOn = computed(() => ui.previewVisible && previewKind(docs.activeTab) !== null)
const logOn = computed(() => previewOn.value && previewKind(docs.activeTab) === 'log')
watch(logOn, active => {
  ui.logViewActive = active
  if (active) {
    ui.findPanelVisible = false
    ui.searchFilesVisible = false
    ui.closeContextMenu()
  }
}, { flush: 'sync', immediate: true })
// 预览不可用（切到非预览语言/关闭预览）时退出全屏，避免编辑器被隐藏后无出口
watch(previewOn, (on) => {
  if (!on && ui.previewFullscreen) ui.exitPreviewFullscreen()
})

/** 查找键位捕获期拦截（P2 Task 6）：编辑器持焦时 Ctrl+F 先被编辑器内置查找消费，
 * 故在 window 捕获期拦下（阻断编辑器与本组件冒泡分发）切换多条件查找面板；
 * 焦点已在面板内时改为聚焦首条件输入（不关闭）。设置对话框打开期间不触发 */
function onFindKeyCapture(ev: KeyboardEvent): void {
  if (ev.defaultPrevented || ui.settingsOpen) return
  if (!matchesBinding(settings.keys.find, ev)) return
  ev.preventDefault()
  ev.stopPropagation()
  const inPanel = ev.target instanceof Element && ev.target.closest('.find-panel') !== null
  if (ui.findPanelVisible && inPanel) ui.focusFindPanel()
  else ui.toggleFindPanel()
}

/** 编辑器域快捷键捕获期分发表（IDEA 键位族）：Ctrl+D / Ctrl+Y / Alt+Shift+方向 /
 * Alt+Shift+Insert / Ctrl+(/Shift+/) / Ctrl+Shift+U/L/T / Alt+Shift+S/D/R/E/T 等
 * 与编辑器内置绑定冲突（多光标、redo、注释、列选），须先于编辑器持焦时的
 * 冒泡处理拦下；editableOnly 项需可编辑普通标签（大文件只读标签放行原生行为），
 * 列模式与菜单一致不分标签状态。焦点在 chrome 输入控件（查找面板等）时不触发
 * （编辑器自身的 .inputarea 除外）。 */
const EDIT_KEY_TABLE: ReadonlyArray<{ action: KeyAction; editableOnly: boolean; run: () => void }> = [
  { action: 'copyLine', editableOnly: true, run: () => docs.runEditorAction('editor.action.copyLinesDownAction') },
  { action: 'deleteLine', editableOnly: true, run: () => docs.runEditorAction('editor.action.deleteLines') },
  { action: 'moveLineUp', editableOnly: true, run: () => docs.runEditorAction('editor.action.moveLinesUpAction') },
  { action: 'moveLineDown', editableOnly: true, run: () => docs.runEditorAction('editor.action.moveLinesDownAction') },
  { action: 'lineComment', editableOnly: true, run: () => docs.runEditorAction('editor.action.commentLine') },
  { action: 'blockComment', editableOnly: true, run: () => docs.runEditorAction('editor.action.blockComment') },
  { action: 'upper', editableOnly: true, run: () => docs.runEditorAction('editor.action.transformToUppercase') },
  { action: 'lower', editableOnly: true, run: () => docs.runEditorAction('editor.action.transformToLowercase') },
  { action: 'titlecase', editableOnly: true, run: () => docs.runEditorAction('editor.action.transformToTitlecase') },
  { action: 'sortAsc', editableOnly: true, run: () => docs.applyLineTransform('sortAsc') },
  { action: 'sortDesc', editableOnly: true, run: () => docs.applyLineTransform('sortDesc') },
  { action: 'dedup', editableOnly: true, run: () => docs.applyLineTransform('dedup') },
  { action: 'rmEmpty', editableOnly: true, run: () => docs.applyLineTransform('rmEmpty') },
  { action: 'transpose', editableOnly: true, run: () => docs.transposeLines() },
  { action: 'columnMode', editableOnly: false, run: () => settings.toggleColumnMode() },
]

function onEditKeyCapture(ev: KeyboardEvent): void {
  if (ev.defaultPrevented || ui.settingsOpen || ui.runDialogVisible || ui.workspaceAliasOpen) return
  // 焦点守卫：chrome 输入控件内不触发编辑器动作（编辑器的 .inputarea 是 textarea 需放行）
  if (ev.target instanceof Element && ev.target.closest('input, textarea:not(.inputarea), select') !== null) {
    return
  }
  const keys = settings.keys
  const editable = docs.activeTab !== null && docs.activeTab.large !== true && !ui.logViewActive
  for (const row of EDIT_KEY_TABLE) {
    if (row.editableOnly && !editable) continue
    if (matchesBinding(keys[row.action], ev)) {
      ev.preventDefault()
      ev.stopPropagation()
      row.run()
      return
    }
  }
}

/** 全局快捷键唯一入口（编辑器实例不注册键位命令）。
 * 键位来自 settings.keys（设置面板可改，响应式即时生效）；模态对话框打开期间不触发 */
function onKeydown(ev: KeyboardEvent): void {
  if (ev.defaultPrevented || ui.settingsOpen || ui.runDialogVisible || ui.workspaceAliasOpen) return
  const keys = settings.keys
  if (matchesBinding(keys.save, ev)) {
    ev.preventDefault()
    docs.saveActive()
  } else if (matchesBinding(keys.saveAs, ev)) {
    ev.preventDefault()
    docs.saveAsActive()
  } else if (matchesBinding(keys.open, ev)) {
    ev.preventDefault()
    sendFileOpen()
  } else if (matchesBinding(keys.newFile, ev)) {
    ev.preventDefault() // 新建空白标签（未保存标签，Ctrl+S 转另存为）
    docs.newTab()
  } else if (matchesBinding(keys.find, ev)) {
    // 冒泡期兜底（编辑器持焦时由捕获期 onFindKeyCapture 先行处理）
    ev.preventDefault()
    ui.toggleFindPanel()
  } else if (matchesBinding(keys.searchFiles, ev)) {
    ev.preventDefault()
    if (ui.searchFilesVisible) ui.searchFilesVisible = false
    else ui.openSearchFiles()
  } else if (matchesBinding(keys.formatDocument, ev)) {
    ev.preventDefault() // P4 统一格式化（IDEA 风格：选区优先，按语言自动分发）
    docs.formatUnified()
  } else if (matchesBinding(keys.preview, ev)) {
    ev.preventDefault() // P3：Markdown 预览分屏开关（仅 Markdown 标签生效）
    ui.togglePreview()
  } else if (matchesBinding(keys.settings, ev)) {
    ev.preventDefault()
    ui.openSettings()
  } else if (matchesBinding(keys.wordWrap, ev)) {
    ev.preventDefault() // P4：自动换行开关（视图菜单同款 action）
    settings.toggleWordWrap()
  } else if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.code === 'KeyP') {
    ev.preventDefault() // P4：打印（拦截浏览器默认打印对话框，走打印视图）
    printCurrent()
  } else if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.code === 'Equal') {
    ev.preventDefault() // 字号增大（固定键位 Ctrl+=，非键位表项）
    settings.bumpFontSize(1)
  } else if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.code === 'Minus') {
    ev.preventDefault() // 字号减小（固定键位 Ctrl+-）
    settings.bumpFontSize(-1)
  } else {
    // P-B 插件命令快捷键：内置键位表全不命中后查插件 commands[].key（冲突跳过）
    const pluginCmd = pluginCommandForEvent(ev, Object.values(settings.keys))
    if (pluginCmd !== null) {
      ev.preventDefault()
      void executePluginCommand(pluginCmd).catch((err: unknown) => {
        void alertBox(tf('plugin.cmdFail', pluginCmd, err instanceof Error ? err.message : String(err)), { kind: 'error' })
      })
    }
  }
}

/* ---- P4 打印：@media print 隐藏 chrome、仅输出打印视图（文件名标题 + 正文 pre）。
 * window.print 为同步调用，printing 标志驱动下一帧渲染打印节点，完成后复位 ---- */
const printing = ref(false)

function printCurrent(): void {
  const tab = docs.activeTab
  if (tab === null) return
  printing.value = true
  void nextTick(() => {
    window.print()
    printing.value = false
  })
}

/** fileIOError 的 op → 动词（P3 Task 6 扩展 readLines/search/slice；P4 扩展 diff） */
function ioOpLabel(op: string): string {
  const labels: Record<string, string> = {
    open: t('doc.ioOpen'),
    saveAs: t('doc.ioSaveAs'),
    reinterpret: t('doc.ioReinterpret'),
    readLines: t('doc.ioRead'),
    search: t('doc.ioSearch'),
    slice: t('doc.ioSlice'),
    diff: t('doc.ioDiff'),
  }
  return labels[op] ?? t('doc.ioSave')
}

onHostMessage((msg) => {
  switch (msg.t) {
    case 'bootVeil':
      bootAlpha.value = msg.alpha > 0 ? msg.alpha : null
      break
    case 'fileOpened':
      // 同 sessionRestore：启动文件（宿主 Init 直发）装载未落定时排队
      if (pluginsReady.value) void docs.openFromHost(msg)
      else pendingFileOpened = msg
      break
    case 'fileLarge':
      void docs.openLargeFromHost(msg)
      break
    case 'fileReopened':
      docs.applyReopened(msg)
      break
    case 'linesRead':
      docs.handleLinesRead(msg)
      break
    case 'sliceSaved':
      docs.handleSliceSaved(msg)
      break
    case 'fileSaved':
      docs.handleFileSaved(msg.path)
      break
    case 'fileSaveMissing':
      void docs.handleFileSaveMissing(msg.path)
      break
    case 'fileIOError':
      if (msg.op === 'saveAs') docs.clearPendingSaveAs()
      void alertBox(tf('doc.ioFail', ioOpLabel(msg.op), msg.error), { kind: 'error' })
      break
    case 'settingsLoaded':
      useSettings().applyEditor(msg.editor)
      break
    case 'sessionRestore':
      // shellReady 先于插件装载（两段式 ready）：装载未落定时排队，
      // 保证标签建模时插件静态贡献已合并（P-A 语义）
      if (msg.session === null) break
      if (pluginsReady.value) void docs.restoreFromSession(msg.session)
      else pendingSession = msg.session
      break
    case 'recentFiles':
      docs.setRecentFiles(msg.files)
      break
    case 'recentWorkspacesList':
      docs.setRecentWorkspaces(msg.paths, msg.aliases)
      break
    case 'fileOpenCancelled':
      docs.clearPendingSaveAs() // 打开与另存为共用取消回包
      break
    case 'diffLoaded':
      // P4 文件对比：挂活动标签 diffTarget（大文件标签已被菜单置灰，此处再防御一层）
      void docs.startDiff(msg.path, msg.text)
      break
    case 'diffCancelled':
      break // 用户取消对比文件选择，静默
    case 'recoveryCandidates':
      docs.setRecoveryCandidates(msg.files.map((f) => f.path))
      break
    case 'backupContent':
      if (msg.error !== undefined) void alertBox(tf('doc.recoveryFail', msg.path, msg.error), { kind: 'error' })
      else docs.applyBackup(msg.path, msg.text)
      break
    case 'workspaceRoot':
      // P4 工作区：选中目录即设根并展开侧栏（null = 用户取消，静默）；
      // 补发最近工作区查询——workspaceOpenPath 经此回包打开时，列表置顶/别名
      // 变化需刷新文件菜单（workspaceOpen 对话框路径同享此刷新）
      if (msg.path !== null) {
        ui.workspaceRoot = msg.path
        ui.workspaceVisible = true
        sendRecentWorkspaces()
      }
      break
    case 'memInfoResult':
      // 关于对话框内存快照（aboutMem.ts 模块级状态，对话框只读消费）
      memState.current = {
        hostWS: msg.hostWS,
        hostPriv: msg.hostPriv,
        webWS: msg.webWS,
        webPriv: msg.webPriv,
        webProcCount: msg.webProcCount,
        error: msg.error ?? null,
      }
      break
    case 'memReleaseResult': {
      // 修剪结果：toast（部分失败 warn / 整体失败 error）+ 立即刷新快照数字
      memState.releaseBusy = false
      if (msg.error !== undefined) {
        void alertBox(tf('about.releaseFail', msg.error), { kind: 'error' })
      } else if (msg.failedProc > 0) {
        void alertBox(tf('about.releasePartial', msg.releasedProc, msg.failedProc), { kind: 'warn' })
      } else {
        void alertBox(tf('about.releaseDone', msg.releasedProc), { kind: 'success' })
      }
      sendMemInfo()
      break
    }
    /* ---------- 会议纪要（M1）：出站统一转 meeting store ---------- */
    case 'meetingCreateResult':
      meeting.handleCreateResult(msg)
      break
    case 'meetingActionResult':
      meeting.handleActionResult(msg)
      break
    case 'meetingStatusResult':
      meeting.handleStatusResult(msg)
      break
    case 'meetingEvent':
      meeting.handleEvent(msg)
      break
    case 'meetingSummaryResult':
      meeting.handleSummaryResult(msg)
      break
    case 'meetingAudioMergeResult':
      meeting.handleAudioMergeResult(msg)
      break
    case 'meetingStorageMigrateResult':
      meeting.handleStorageMigrateResult(msg)
      break
    case 'meetingSearchResult':
      meeting.handleSearchResult(msg)
      break
    case 'meetingListResult':
      meeting.handleListResult(msg)
      break
    case 'meetingOpenResult':
      meeting.handleOpenResult(msg)
      break
    /* ---------- 会议设置/参会人档案（P7-M6，meetingConfig store） ---------- */
    case 'meetingSettingsResult':
      meetingConfig.handleSettingsResult(msg)
      break
    case 'meetingProfilesResult':
      meetingConfig.handleProfilesResult(msg)
      break
    default:
      break // init：P0 兼容消息，暂不处理
  }
})

onMounted(() => {
  window.addEventListener('keydown', onFindKeyCapture, true) // 捕获期：先于编辑器内置 Ctrl+F
  window.addEventListener('keydown', onEditKeyCapture, true) // 捕获期：先于编辑器内置行操作/列选键
  window.addEventListener('keydown', onKeydown)
  restartAutosave()
  restartMeetingTick()
  // 两段式 ready 第一段：Vue chrome 挂载完成即发 —— 宿主收到即 reveal 显示窗口，
  // 编辑器/插件后台继续装载（会话恢复/启动文件在装载落定前排队，见「启动就绪信号」）
  if (!shellReadySent) {
    shellReadySent = true
    sendReady()
  }
  sendSettingsGet()
  sendRecentFiles() // 预热最近文件列表（文件菜单展开时还会刷新）
  // 顺序固定：先等编辑器门控（原生线由 editor-shim 同步提供），再装载插件——
  // 插件静态贡献合并与 activate 都可能用到编辑器 API。
  void loadEditorApi()
    .then(() => {
      shimReady.value = true
      return initPlugins()
    })
    .then(() => {
      pluginsReady.value = true
    })
    .catch((err: unknown) => {
      // 失败也放行（排队中的会话恢复/启动文件照常冲刷），后续文件打开再报错
      console.error('[editor/插件] 装载失败', err)
      shimReady.value = true
      pluginsReady.value = true
    })
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onFindKeyCapture, true)
  window.removeEventListener('keydown', onEditKeyCapture, true)
  window.removeEventListener('keydown', onKeydown)
  if (autosaveTimer !== undefined) window.clearInterval(autosaveTimer)
  if (meetingTickTimer !== undefined) window.clearInterval(meetingTickTimer)
})
</script>

<template>
  <!-- naive 主题接线（2026-10-31 菜单批）：useNaiveTheme 的 naiveTheme 一直在等
       这个挂载点——此前全仓没有 Provider，所有 naive 组件跑缺省 light 主题
       （暗色应用里菜单/下拉白面板的根因）。abstract 渲染零包装元素，V 线树形
       不变；green 走 light（chrome 变量层供底色，见 native/index.ts 口径）。 -->
  <AppConfigProvider abstract :theme="naiveTheme">
  <div class="app-shell">
    <header class="titlebar">
      <span class="title">CrabPad</span>
      <MenuBar @open-settings="ui.openSettings()" @open-about="ui.openAbout()" @open-licenses="ui.openLicenses()" @open-meeting="ui.openMeetingMode()" @print="printCurrent()" />
      <div class="drag-region" @mousedown="onDragStart"></div>
      <div class="window-controls">
        <button :title="t('win.min')" @click="sendWindowMin()">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><path d="M3.5 8h9" /></svg>
        </button>
        <button :title="t('win.max')" @click="sendWindowMax()">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><rect x="3.5" y="3.5" width="9" height="9" rx="1" /></svg>
        </button>
        <button :title="t('win.close')" class="close" @click="requestClose()">
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><path d="m3.5 3.5 9 9" /><path d="m12.5 3.5-9 9" /></svg>
        </button>
      </div>
    </header>

    <div class="app-body">
      <div class="editor-area">
        <div class="editor-cols">
          <WorkspacePane v-if="ui.workspaceVisible" />
          <div class="editor-main">
            <TabBar v-if="docs.tabs.length > 0" />
            <RecoveryBanner v-if="docs.recoveryCandidates.length > 0" />
            <div class="editor-stack">
              <!-- 跨文件查找：编辑区顶部居中的浮层卡片（不占流内高度、不推挤编辑器） -->
              <Transition name="find">
                <div v-if="ui.searchFilesVisible" class="sif-layer">
                  <SearchInFilesPanel />
                </div>
              </Transition>
              <!-- P4 IDEA 风格浮层查找面板（editor-stack 已 relative，绝对定位于编辑区右上） -->
              <Transition name="find">
                <FindPanel v-if="ui.findPanelVisible" />
              </Transition>
              <!-- P3 Task 6：大文件模式角标（只读窗口 + 「编辑此区域」入口；移至左下，避开查找浮层） -->
              <div v-if="docs.activeTab?.large && !logOn" class="large-mode-bar">
                <span>{{ t('main.large') }}</span>
                <AppButton size="small" @click="docs.editLargeRegion()">{{ t('main.editRegion') }}</AppButton>
              </div>
              <div class="editor-split" :class="{ 'preview-fullscreen': ui.previewFullscreen && previewOn && !logOn }">
                <EditorHost :style="logOn ? { display: 'none' } : undefined" @ready="onEditorReady" />
                <!-- 日志视图独占编辑区，但保留编辑器实例与原 rope，退出恢复原编辑状态。 -->
                <LogViewer v-if="logOn" :key="docs.activeTab?.id" :path="docs.activeTab?.path ?? ''" />
                <!-- Markdown/SVG 仍走原插件分屏预览，不消费日志窗口。 -->
                <PreviewPane v-else-if="previewOn" />
              </div>
              <div v-if="docs.tabs.length === 0" class="main-area">
                <span>{{ t('main.empty') }}</span>
                <div class="main-area-buttons">
                  <AppButton type="primary" @click="openFile">{{ t('main.open') }}</AppButton>
                  <AppButton @click="docs.newTab()">{{ t('main.new') }}</AppButton>
                </div>
              </div>
            </div>
          </div>
        </div>
        <!-- M1 会议模式全屏工作台（覆盖编辑区，退出回原标签；关闭经 exitMode 确认流） -->
        <MeetingMode v-if="ui.meetingModeVisible" @close="onMeetingClose()" />
      </div>
    </div>

    <StatusBar />

    <SettingsDialog v-if="ui.settingsOpen" />
    <AboutDialog v-if="ui.aboutOpen" />
    <LicensesDialog v-if="ui.licensesOpen" />
    <RunDialog v-if="ui.runDialogVisible" />
    <WorkspaceAliasDialog v-if="ui.workspaceAliasOpen" />
    <!-- P4 编辑器右键菜单（fixed 定位随 ui.contextMenu；接管编辑器内置英文菜单） -->
    <ContextMenu />
    <!-- 全局消息弹窗（原生 alert/confirm 的现代化替代，唯一实例） -->
    <MessageBox />

    <!-- P4 打印视图：仅 @media print 下可见（styles.css），printing 标志驱动渲染窗口 -->
    <div v-if="printing" class="print-root">
      <h1>{{ basename(docs.activeTab?.path ?? null) }}</h1>
      <pre>{{ docs.activeTab?.model.getValue() ?? '' }}</pre>
    </div>

    <!-- 首屏过渡：宿主在 reveal 时推入（alpha=1），随后阶梯降至 0 撤下；
         底色与启动清屏同源（--chrome），窗口首现与系统纠正尺寸都不露黑底 -->
    <div v-if="bootAlpha !== null" class="boot-veil" :style="{ opacity: bootAlpha }" aria-hidden="true">
      <div class="boot-lockup" :style="{ opacity: bootLockAlpha }">
        <div class="boot-mark">
          <svg viewBox="0 0 256 256" fill="none" stroke="#ffffff">
            <path d="M145.1 94.6A50 50 0 1 0 145.1 161.4" stroke-width="30" />
            <path d="M184 92H202M193 92V164M184 164H202" stroke-width="12" stroke-linecap="round" />
          </svg>
        </div>
        <div class="boot-word">
          <span class="boot-name">CrabPad</span>
          <span class="boot-hint">{{ t('boot.hint') }}</span>
        </div>
      </div>
    </div>
  </div>
  </AppConfigProvider>
</template>
