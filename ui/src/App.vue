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
 * `author.tbl` 已重编——主按钮吃 naive 绿，不再走 `--accent` 近黑）。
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
import { AppTitleBar } from 'crabpad-sdk/shell'
import { useWindow } from 'crabpad-sdk/window'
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
import { AppConfigProvider, AppButton } from 'crabpad-ui'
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

/** 窗口关闭统一守卫（标题栏 ✕、菜单「退出」、系统 Alt+F4 同走 SDK onCloseRequested）：
 * 会议进行中弹确认框，取消则阻止关闭；确认放行前落盘当前会话快照。 */
let unsubCloseRequested: (() => void) | null = null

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

/* P3 深浅主题：theme → <html data-theme>（全局 `<style>` 的深色变量组按此选择器生效，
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
 * 内联 style，全局 `<style>` 全部 chrome 字号以 var() 相对推导（次级文字 -1/-2px 档），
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
  if (window.crabpad?.window) {
    unsubCloseRequested = useWindow().onCloseRequested((event) => {
      if (meeting.isActive) {
        return confirmBox(t('meeting.confirmWindowClose'), { kind: 'warn', danger: true }).then((ok) => {
          if (!ok) {
            event.preventDefault()
            return
          }
          docs.saveSessionForExit()
        })
      }
      docs.saveSessionForExit()
    })
  }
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
  unsubCloseRequested?.()
  unsubCloseRequested = null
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
    <AppTitleBar
      flat
      title="CrabPad"
      bar-class="titlebar"
      title-class="title"
      drag-class="drag-region"
      controls-class="window-controls"
    >
      <template #menu>
        <MenuBar @open-settings="ui.openSettings()" @open-about="ui.openAbout()" @open-licenses="ui.openLicenses()" @open-meeting="ui.openMeetingMode()" @print="printCurrent()" />
      </template>
      <template #controls="{ minimize, toggleMaximize, close }">
        <div class="window-controls">
          <button :title="t('win.min')" @click="minimize()">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><path d="M3.5 8h9" /></svg>
          </button>
          <button :title="t('win.max')" @click="toggleMaximize()">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><rect x="3.5" y="3.5" width="9" height="9" rx="1" /></svg>
          </button>
          <button :title="t('win.close')" class="close" @click="close()">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"><path d="m3.5 3.5 9 9" /><path d="m12.5 3.5-9 9" /></svg>
          </button>
        </div>
      </template>
    </AppTitleBar>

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

    <!-- P4 打印视图：仅 @media print 下可见（全局 `<style>`），printing 标志驱动渲染窗口 -->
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

<style>
/* 全局作者样式（唯一 CSS 源）：由 crabpad-sdk 构建从本 SFC 的 inline <style> 收集，
 * 经 crabpad-stylec 编译成 author.tbl；原生声明子集外的浏览器专用声明一律不写。 */
/* P3 深浅主题：变量在 :root（浅色）定义，深色组挂在 <html data-theme='dark'>
 * （App.vue watchEffect 驱动）；组件一律消费变量，主题切换零改动继承。
 * 主题色系统「曜石黑 + 珊瑚光标」（方案 D）：accent 黑白反转（浅黑/深白），
 * 珊瑚 #FF6B45 仅存在于 logo 品牌层；--accent-fg 为 accent 底上的前景色。 */
:root {
  --chrome: #f5f5f7;
  --surface: #ffffff;
  --text: #1d1d1f;
  --text2: #86868b;
  --accent: #1d1d1f;
  --accent-hover: #3a3a3e;
  --accent-fg: #ffffff;
  --border: #e8e8ed;
  --hover: #e8e8ed;
  --hover2: #dcdce1;
  --shadow-menu: 0 0 0 1px rgba(0, 0, 0, 0.06), 0 2px 6px rgba(0, 0, 0, 0.10),
    0 8px 24px rgba(0, 0, 0, 0.16);
  --shadow-modal: 0 16px 48px rgba(0, 0, 0, 0.22);
  --scrollbar-thumb: #c2c2c7;
  --scrollbar-thumb-hover: #a2a2a8;
  /* 全局交互蓝（IDEA 新 UI 交互蓝；查找图标钮/Aa 激活 + 十字阴影悬停定位，accent 保持黑白反转） */
  --find-blue: #3574f0;
}

:root[data-theme='dark'] {
  --chrome: #1e1e20;
  --surface: #252528;
  --text: #e8e8ea;
  --text2: #98989d;
  --accent: #e8e8ea;
  --accent-hover: #c8c8cc;
  --accent-fg: #1d1d1f;
  --border: #3a3a3d;
  --hover: #3a3a3d;
  --hover2: #323236;
  --shadow-menu: 0 8px 24px rgba(0, 0, 0, 0.5);
  --shadow-modal: 0 16px 48px rgba(0, 0, 0, 0.6);
  --scrollbar-thumb: #45454a;
  --scrollbar-thumb-hover: #57575c;
  --find-blue: #548af7;
}

/* 护眼主题（豆沙绿）：浅色系第三底座，color-scheme 保持 light；
 * 组件全走变量零改动继承；色值基线同步回填宿主 paint_splash/背景刷/WebHost 底色 */
:root[data-theme='green'] {
  --chrome: #cfedd4;
  --surface: #c7edcc;
  --text: #1d1d1f;
  --text2: #5f6b61;
  --accent: #1d1d1f;
  --accent-hover: #3a3a3e;
  --accent-fg: #ffffff;
  --border: #b5d6bc;
  --hover: #b5d6bc;
  --hover2: #a9ccb1;
  --shadow-menu: 0 0 0 1px rgba(0, 0, 0, 0.06), 0 2px 6px rgba(0, 0, 0, 0.10),
    0 8px 24px rgba(0, 0, 0, 0.16);
  --shadow-modal: 0 16px 48px rgba(0, 0, 0, 0.22);
  --scrollbar-thumb: #9cc4a4;
  --scrollbar-thumb-hover: #7fb089;
  --find-blue: #3574f0;
}

/* ---- P4 界面字体基准（IDEA 式）：--ui-font / --ui-font-size 由 App.vue 注入 <html>
 * 内联 style（settings.uiFontFamily/uiFontSize 驱动）；本表所有 chrome 字号相对推导：
 * 基准 = var(--ui-font-size)，次级文字 -1px（--fs-m）/ -2px（--fs-s），标题 +2px。
 * 控件高度一律 min-height（内容撑高兜底），防字号变大挤压。---- */
:root {
  --ui-font-size: 13px;
  --fs-m: calc(var(--ui-font-size) - 1px);
  --fs-s: calc(var(--ui-font-size) - 2px);
  /* 模态弹窗顶部锚定高度（弹窗统一在视口上三分之一带内出现，不遮工作区中央内容） */
  --dialog-top: clamp(40px, 14vh, 200px);
  /* 会议模式控制条按钮分组间距（组内 6px，组间用本值拉开语义） */
  --mm-group-gap: 18px;
}

/* 全局 reset：font-family 严禁挂 * ——它会直接命中 旧编辑器 行容器/文本 span（优先于
 * 继承），阻断 .view-lines 上 旧编辑器 注入字体的继承链，导致编辑器字体设置静默失效
 * （代码被 Segoe UI 比例字体渲染：字间距不均、空格宽度飘忽）。字体统一挂 body 继承。 */
* { margin: 0; padding: 0; box-sizing: border-box; }

html, body, #app { height: 100%; overflow: hidden; }

body {
  background: var(--chrome);
  color: var(--text);
  font-family: var(--ui-font, 'Microsoft YaHei', 'Segoe UI', sans-serif);
  font-size: var(--ui-font-size);
  user-select: none;
}

/* 表单控件默认不继承字体（UA 样式表）：显式随宿主，与全局 * 规则时代观感一致 */
button, input, select, textarea { font-family: inherit; }


/* ---- 布局骨架：标题栏 / 菜单栏 / 主区 / 状态栏 ---- */
.app-shell { display: flex; flex-direction: column; height: 100%; position: relative; }

.titlebar {
  min-height: 44px;
  display: flex;
  align-items: center;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  padding-left: 16px;
  gap: 8px;
}
.titlebar .title { font-size: var(--ui-font-size); font-weight: 600; flex-shrink: 0; }
.titlebar .drag-region {
  flex: 1; height: 100%;
}

.window-controls { display: flex; height: 100%; }
.window-controls button {
  width: 46px; height: 100%;
  border: 0; background: transparent; cursor: pointer;
  display: flex; align-items: center; justify-content: center;
  color: var(--text2); font-size: 14px;
}
/* 标题栏按钮用真矢量图形：旧实现是 Unicode 字形 – □ ✕，字体回退导致
 * 三个符号大小不一、墨迹整体偏左（按 46px 槽位居中，视觉却不在槽位中心）。 */
.window-controls button svg { width: 16px; height: 16px; flex-shrink: 0; }
.window-controls button:hover { background: var(--hover); color: var(--text); }
.window-controls button.close:hover { background: #ff5f57; color: #fff; }

/* ---- P2：菜单栏（并入标题栏一行：标题右侧） ----
 * 下拉/子菜单/标题三态全部由 naive NDropdown + NButton 承载（MenuBar.vue），
 * chrome 层只保留「选项行内内容」的排版规则：`.n-dropdown-option` 的行高、
 * padding、背景、hover 与右侧 ▾ 都是 naive 的规则，这里不得再声明同名属性
 * （naive 层先应用、chrome 权威层后应用，同名属性 chrome 会赢 = 组件被悄悄
 * 打回旧着色）。`.menubar` 保持非定位：下拉的 translate 基准取最近定位祖先
 * （`.app-shell` 原点 0,0），这里加 `position:relative` 会把浮层锚点搬进标题栏。 */
.menubar {
  height: 100%;
  display: flex;
  align-items: center;
  padding: 0 2px;
  flex-shrink: 0;
}
/* naive 的 `text` 变体**按设计不给自己任何盒度量**：Button.mjs 把
 * `--n-padding`/`--n-height`/`--n-border-radius` 打成 `initial`、`--n-color*` 打成
 * `#0000`（见 naive-ui/es/button/src/Button.mjs:342-347），于是 `.n-button{padding:
 * var(--n-padding)}` 解析成 0 —— 六个标题贴成一排「文件编辑视图运行工具帮助」，
 * 悬停与展开也没有任何底色。这三项是 naive 交给调用方的排版量，不是组件外观，
 * 故由 chrome 声明；文字三态色仍走 naive 的 `--n-text-color*`（这里不碰）。
 * 展开态的类是 naive 的 `.n-button--pressed`（`:pressed` prop），不是旧的 `.open`。 */
.menu-title {
  padding: 8px 12px;
  border-radius: 6px;
}
.menu-title:hover { background: var(--hover); }
.menu-title.n-button--pressed { background: var(--hover2); }
.menu-item {
  display: flex; align-items: center;
  width: 100%; padding: 6px 10px;
  border: 0; background: transparent; border-radius: 5px;
  font-size: var(--ui-font-size); color: var(--text); text-align: left;
  cursor: pointer;
}
.menu-item:hover:not(.disabled):not(:disabled) { background: var(--hover); }
.menu-item:disabled, .menu-item.disabled { color: var(--text2); cursor: default; }
.mi-label { flex: 1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
/* 快捷键右对齐（与文字最小间距 24px，防长文字收缩时贴死） */
.mi-shortcut { margin-left: 24px; color: var(--text2); font-size: var(--fs-m); flex-shrink: 0; }
/* 勾选列：全部菜单项（含子菜单项）常驻占位，✓列与文字小间距，保证各行文字左对齐同一起点 */
.mi-check { width: 16px; margin-right: 8px; flex-shrink: 0; font-size: var(--fs-m); color: var(--text); }
.menu-sep { height: 1px; background: var(--border); margin: 4px 8px; }
/* naive 下拉行内（render-label / render-icon）：撑满选项单元格才能把 shortcut/remove 推到右缘 */
.mi-row { display: flex; align-items: center; width: 100%; }
.mi-tick { margin-right: 8px; flex-shrink: 0; font-size: var(--fs-m); color: var(--text); }
/* 最近工作区行尾 ✕：naive 选项行的 hover 只改文字色（不给我们挂 :hover 的余地），
 * 故常驻显示、只做低对比；仅删记录不打扰当前工作区 */
.mi-ws-remove {
  margin-left: 12px;
  padding: 0 4px;
  border-radius: 4px;
  color: var(--text2);
  font-size: var(--fs-s);
  flex-shrink: 0;
  line-height: 1;
  cursor: pointer;
}
.mi-ws-remove:hover { color: #e5484d; }

/* ---- P4 编辑器右键菜单（ContextMenu.vue；复用 menu-item/mi-* 视觉，fixed 随指针） ---- */
.ctx-menu {
  position: fixed; z-index: 120; /* 高于编辑区(5)/面板，低于模态遮罩(150)与消息弹窗(200) */
  min-width: 220px; padding: 4px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  box-shadow: var(--shadow-menu);
}

/* ---- P2：主区空态（覆盖在常驻编辑器之上的遮罩） ---- */
.main-area {
  position: absolute; inset: 0; z-index: 5;
  display: flex; flex-direction: column; align-items: center; justify-content: center;
  gap: 12px;
  background: var(--chrome);
  color: var(--text2);
  font-size: var(--ui-font-size);
}
.main-area-buttons { display: flex; gap: 10px; }
.statusbar {
  min-height: 26px;
  display: flex;
  align-items: center;
  gap: 16px;
  background: var(--surface);
  border-top: 1px solid var(--border);
  padding: 0 12px;
  color: var(--text2);
  font-size: var(--fs-s);
}

/* ---- P1：标签栏 ---- */
/* 标签栏行（P4）：可滚动标签区 + 右侧固定操作区（统一预览按钮不随标签滚动） */
.tabbar-row {
  display: flex;
  align-items: stretch;
  min-height: 34px;
  flex-shrink: 0;
  background: var(--chrome);
  border-bottom: 1px solid var(--border);
}
.tabbar {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: flex-end;
  padding: 4px 0 0 8px;
  gap: 4px;
  overflow-x: auto;
  overflow-y: hidden;
}
.tab {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 30px;
  padding: 0 10px;
  border-radius: 6px 6px 0 0;
  border: 1px solid transparent;
  border-bottom: 0;
  cursor: pointer;
  color: var(--text2);
  font-size: var(--fs-m);
  background: transparent;
  max-width: 200px;
  flex-shrink: 0;
}
.tab:hover { background: var(--hover); }
.tab.active { background: var(--surface); border-color: var(--border); color: var(--text); }
.tab .dirty-dot { color: var(--accent); font-size: 9px; line-height: 1; }
.tab .tab-name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.tab .tab-close {
  display: flex; align-items: center; justify-content: center;
  width: 16px; height: 16px; border-radius: 4px;
  color: var(--text2); font-size: var(--fs-s); line-height: 1;
}
.tab .tab-close:hover { background: var(--hover2); color: var(--text); }

/* 标签行尾「新建标签」按钮（+，随标签区滚动；Ctrl+N 同款动作） */
.tabbar .tab-new {
  display: flex; align-items: center; justify-content: center;
  width: 28px; height: 28px;
  border: none; border-radius: 5px;
  background: transparent; color: var(--text2);
  font-size: 15px; line-height: 1;
  cursor: pointer; flex-shrink: 0;
}
.tabbar .tab-new:hover { background: var(--hover2); color: var(--text); }

/* 标签行首工作区开关 / 右侧预览开关（Lucide 双态 SVG）：
 * 点亮 = 品牌珊瑚色底横线（与标签脏点同源）；图标随状态整体切换 */
.tabbar .tab-new.ws-toggle { position: relative; }
.tabbar .tab-new.ws-toggle.on { color: var(--text); }
/* 点亮指示条用真子元素：V 线丢弃伪元素规则（::after 永不出现） */
.toggle-indicator {
  display: none; position: absolute; left: 8px; bottom: 0;
  width: 12px; height: 2.5px; border-radius: 2px; background: var(--brand, #FF6B45);
}
.tabbar .tab-new.ws-toggle.on .toggle-indicator,
.tabbar-actions .preview-toggle.on .toggle-indicator { display: block; }
.tabbar .tab-new.ws-toggle svg { transition: opacity .15s ease, transform .15s ease; }

/* 标签栏右侧操作区：统一预览按钮（P4；Lucide eye/eye-off 双态，点亮 = 预览开启） */
.tabbar-actions {
  display: flex;
  align-items: center;
  padding: 0 6px;
  flex-shrink: 0;
}
.tabbar-actions .preview-toggle {
  width: 28px;
  height: 28px;
  margin: 2px 0 1px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--text2);
  cursor: pointer;
  position: relative;
}
.tabbar-actions .preview-toggle:hover:not(:disabled) { background: var(--hover2); color: var(--text); }
.tabbar-actions .preview-toggle.on { color: var(--text); }
.tabbar-actions .preview-toggle svg { transition: opacity .15s ease, transform .15s ease; }
.tabbar-actions .preview-toggle:disabled { opacity: 0.35; cursor: default; }

/* ---- P1：编辑器宿主（editor-stack 提供定位上下文给空态遮罩） ---- */
.editor-area { flex: 1; min-width: 0; display: flex; flex-direction: column; min-height: 0; position: relative; }
.editor-stack { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
.editor-split { flex: 1; min-height: 0; min-width: 0; display: flex; }
.editor-host { flex: 1; min-height: 0; min-width: 0; }
/* P4 同文件双视图：主/副编辑器并排（外层保持 flex:1 参与预览三栏布局） */
.editor-host-split { flex: 1; min-height: 0; min-width: 0; display: flex; }
.editor-host-split .editor-host { flex: 1; }
.editor-host-split .editor-host-secondary { border-left: 1px solid var(--border); }
/* P4 分栏拖柄：主/副容器之间 6px 热区（flexGrow 比例由 EditorHost inline style 绑定）；
 * 视觉对齐 VS Code/IDEA 分栏：1px 中线 + hover/拖动高亮 */
.split-sash { flex: 0 0 6px; background: transparent; position: relative; transition: background .12s ease; }
.split-sash-line { position: absolute; left: 2px; top: 0; bottom: 0; width: 1px; background: var(--border); }
.split-sash:hover .split-sash-line, .split-sash:active .split-sash-line { background: var(--accent); width: 2px; left: 1px; }
/* P4 文件对比：DiffEditor 铺满编辑区（继承 .editor-host 的 flex:1） */
.editor-host-diff { width: 100%; }
.diff-wrap { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; }

/* ---- P4 迭代 2：对比/合并工具条与三栏合并视图（IDEA 式） ---- */
.diff-toolbar, .merge-toolbar {
  flex: 0 0 auto; display: flex; align-items: center; gap: 4px;
  padding: 2px 8px; border-bottom: 1px solid var(--border);
  font-size: 12px; color: var(--fg); user-select: none;
}
.diff-toolbar-label, .merge-side-label { opacity: .65; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 30%; }
.merge-spacer { flex: 1; }
.merge-count { opacity: .65; margin: 0 4px; white-space: nowrap; }
.merge-pane { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; }
.merge-body { flex: 1; min-height: 0; display: flex; }
.merge-ed { min-width: 0; height: 100%; }
/* 合并分隔带：差异箭头层 + 拖宽热区（IDEA 式中央 gutter 语义） */
.merge-gutter {
  flex: 0 0 18px; position: relative; overflow: hidden;
  border-left: 1px solid var(--border);
}
.merge-gutter:hover, .merge-gutter.dragging { background: color-mix(in srgb, var(--accent) 12%, transparent); }
.merge-arrow {
  position: absolute; left: 1px; width: 16px; height: 18px; padding: 0;
  border: none; border-radius: 3px; background: transparent; color: var(--accent);
  font-size: 11px; line-height: 1; cursor: pointer; z-index: 2;
}
.merge-arrow:hover { background: var(--accent); color: var(--accent-fg); }
/* 差异色块（IDEA 语义：改=蓝 / 增=绿 / 删=红；半透明适配深浅主题） */
.merge-line-mod { background: rgba(9, 105, 218, .16); }
.merge-line-add { background: rgba(46, 160, 67, .18); }
.merge-line-del { background: rgba(248, 81, 73, .16); }
.merge-line-gap { box-shadow: inset 0 1px 0 rgba(128, 128, 128, .5); }
.merge-engine { position: absolute; width: 1px; height: 1px; overflow: hidden; visibility: hidden; }

/* ---- P1：状态栏扩展 ---- */
.statusbar .sb-path {
  max-width: 36%;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.statusbar .sb-spacer { flex: 1; }
.statusbar .sb-dirty { color: var(--accent); }

/* ---- P-C：状态栏插件项 + 插件预览表格 ---- */
.statusbar .sb-plugin { white-space: nowrap; }
.statusbar .sb-plugin.clickable { cursor: pointer; }
.statusbar .sb-plugin.clickable:hover { color: var(--accent); }

/* ---- 状态栏编码项 + BOM 菜单（IDEA 式） ---- */
.statusbar .sb-enc-wrap { position: relative; display: flex; height: 100%; }
.statusbar .sb-enc { display: inline-flex; align-items: center; padding: 0 8px; cursor: pointer; color: inherit; }
.statusbar .sb-enc:hover, .statusbar .sb-enc.open { color: var(--accent); }
.sb-bom-menu {
  position: absolute; right: 0; bottom: calc(100% + 6px); min-width: 170px;
  padding: 4px; z-index: 60; background: var(--surface);
  border: 1px solid var(--border); border-radius: 8px; box-shadow: var(--shadow-menu);
}
.sb-bom-head { padding: 4px 8px 6px; font-size: 11px; color: var(--text2); border-bottom: 1px solid var(--border); margin-bottom: 4px; white-space: nowrap; }
.sb-bom-item {
  display: block; width: 100%; padding: 6px 8px; text-align: left;
  border: none; background: none; color: var(--text); font: inherit;
  border-radius: 6px; cursor: pointer; white-space: nowrap;
}
.sb-bom-item:hover:not(:disabled) { background: var(--hover); }
.sb-bom-item:disabled { color: var(--text2); opacity: 0.45; cursor: default; }
/* 编码转换菜单（状态栏编码项：重读/转码/BOM 分组标签） */
.sb-enc-menu { min-width: 200px; }
.sb-enc-section {
  padding: 5px 8px 2px; font-size: 11px; font-weight: 600; color: var(--text2);
  white-space: nowrap; border-top: 1px solid var(--border); margin-top: 4px;
}
.sb-enc-section.first { border-top: none; margin-top: 0; }
.sb-enc-item { padding: 4px 8px; }
/* 路径项可点击复制 + 「已复制」闪现 */
.statusbar .sb-path-clickable { cursor: pointer; }
.statusbar .sb-path-clickable:hover { color: var(--accent); }
.statusbar .sb-copied { color: var(--accent); white-space: nowrap; margin-left: 4px; }
.toml-preview-table { width: 100%; font-size: 13px; }
.toml-preview-table th, .toml-preview-table td { border: 1px solid var(--border); padding: 4px 10px; text-align: left; }
.toml-preview-table th { background: var(--bg-soft, rgba(127, 127, 127, 0.08)); font-weight: 600; }
.toml-preview-table code { font-family: var(--mono, Consolas, monospace); }

/* ---- P2 Task 5：设置对话框（模态 + 表单 + 快捷键表格） ---- */
.modal-overlay {
  position: fixed; inset: 0; z-index: 150;
  display: flex; align-items: flex-start; justify-content: center;
  /* 顶部锚定（--dialog-top）：弹窗落在视口上三分之一带，不遮工作区中央；矮窗口 40px 下限兜底 */
  padding-top: var(--dialog-top);
  background: rgba(0, 0, 0, 0.32);
}
.modal {
  width: 680px; max-width: calc(100vw - 48px);
  max-height: calc(100vh - var(--dialog-top) - 20px);
  display: flex; flex-direction: column;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 12px;
  box-shadow: var(--shadow-modal);
  overflow: hidden;
}
.modal-header { padding: 14px 20px 8px; }
.modal-header h2 { font-size: calc(var(--ui-font-size) + 2px); font-weight: 600; }
.modal-body { padding: 2px 20px 12px; overflow-y: auto; }
.modal-footer {
  display: flex; justify-content: flex-end; gap: 10px;
  padding: 12px 20px;
  border-top: 1px solid var(--border);
  background: var(--chrome);
}
.settings-section { padding: 10px 0; }
.settings-section + .settings-section { border-top: 1px solid var(--border); }
.settings-section h3 { font-size: var(--fs-m); color: var(--text2); font-weight: 600; }
.section-head { display: flex; align-items: center; justify-content: space-between; }
.field-row { display: flex; align-items: center; gap: 12px; padding: 6px 0; }
.field-row > label { width: 64px; flex-shrink: 0; }
.field-row .hint { color: var(--text2); font-size: var(--fs-s); }
/* 本地 ASR 引擎状态行：ok = 运行中，warn = 未检测到内置引擎 */
.field-row .hint.ok { color: var(--ok, #3aa257); }
.field-row .hint.warn { color: var(--warn, #c07f2f); }

.modal input[type='number'] {
  min-height: 28px; padding: 0 8px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface); color: var(--text);
  font-size: var(--ui-font-size); user-select: text;
}
.modal input[type='number'] { width: 58px; text-align: center; }
.modal input:disabled { background: var(--chrome); color: var(--text2); }
.modal input:focus {
  outline: 2px solid rgba(0, 122, 255, 0.35);
  outline-offset: 0;
}

.stepper { display: flex; align-items: center; gap: 6px; }
.stepper button {
  width: 26px; min-height: 26px; padding: 0;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface); color: var(--text);
  font-size: var(--ui-font-size); cursor: pointer;
}
.stepper button:hover:not(:disabled) { background: var(--hover); }
.stepper button:disabled { color: var(--text2); cursor: default; }

.pill-group { display: flex; gap: 6px; }
/* 主题/行距段：配色/高度/字号全由 naive `.n-button` 提供（选中态走 type="primary"），
 * 本类只留 pill 圆角钩子（chrome 层在 naive 层之后，同特异性下本值胜出）。 */
.pill { border-radius: 13px; }
/* naive 按钮的描边画在子节点（__border/__state-border）上，其 `border-radius: inherit`
 * 在本引擎不解析（圆角也非继承属性）→ 描边恒直角。`.pill` 把圆角抬到 13px 后，
 * 白底胶囊配方角描边、绿底却是圆角，肉眼可见不对称，故对子描边显式同值。 */
.pill .n-button__border,
.pill .n-button__state-border { border-radius: 13px; }

/* 存储区（P3 Task 7 设置对话框） */
.cache-path {
  flex: 1; min-width: 0; height: 28px; padding: 0 8px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--chrome); color: var(--text2);
  font-size: var(--fs-m); user-select: text;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.cache-size { min-width: 72px; font-size: var(--ui-font-size); user-select: text; }
.cache-restart-note { margin: 4px 0 0; color: var(--warn, #c2410c); font-size: var(--fs-s); }

/* 会议存储迁移结果（Task 6 设置面板；复用 .field-row 布局，逐源一行：路径 + 状态/失败原因） */
.mig-title { font-size: var(--fs-s); color: var(--text2); user-select: text; }
.mig-path { min-width: 0; max-width: 320px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--fs-s); user-select: text; }
.mig-fail { color: #e06c75; }

/* 插件管理（P-A 设置面板；复用既有 --fs-s 次级字号，无 --danger 变量故用字面错误红） */
.plugin-row { align-items: flex-start; }
.plugin-info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.plugin-title { display: flex; gap: 6px; align-items: center; }
.plugin-name { font-weight: 600; }
.plugin-version { font-size: var(--fs-s); opacity: 0.6; }
.plugin-error { color: #e06c75; font-size: var(--fs-s); }
.plugin-error-text { color: #e06c75; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.plugin-system-badge {
  font-size: var(--fs-s);
  line-height: 1;
  padding: 2px 6px;
  border-radius: 4px;
  background: color-mix(in srgb, var(--accent) 18%, transparent);
  color: var(--accent);
  align-self: center;
}

/* 开关族（旧 `.toggle` + `.toggle-knob`）已随 naive 批次二整体退场：前台件一律
 * `AppSwitch`（naive `n-switch` 自带滑块与 `--n-rail` 色）。留一条口径备忘：
 * V-line 引擎按设计丢弃全部伪元素规则（cssrules.rs 的
 * pseudo_element_rules_are_dropped），所以任何「靠 ::after 画出来的子形状」在
 * 原生渲染下都不会上屏——滑块必须是真子元素（naive 正是这么做的）。另记一条：
 * 圆角一律写**像素**，`50%` 这类百分比在声明解析里给 0
 * （见 vline/style.rs border-radius 分支），写 50% 滑块会画成方块。 */

.key-row { display: flex; align-items: center; gap: 8px; padding: 5px 0; }
.key-row .key-name { flex: 1; min-width: 0; }
.keycap {
  min-width: 200px; text-align: center;
  padding: 3px 10px;
  border: 1px solid var(--border); border-radius: 5px;
  background: var(--chrome);
  font-family: Consolas, monospace;
  font-size: var(--fs-m); color: var(--text);
  flex-shrink: 0;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.keycap.none { color: var(--text2); }
.keycap.recording { color: var(--accent); border-color: var(--accent); }
.key-row.conflict .key-name,
.key-row.conflict .keycap { color: #ff3b30; border-color: #ff3b30; }
.conflict-warn { color: #ff3b30; font-size: var(--fs-s); flex-shrink: 0; }
.keys-conflict-banner { color: #ff3b30; font-size: var(--fs-m); margin-top: 6px; }

/* ---- P2 Task 6：多条件查找面板 → P4 IDEA 风格浮层（编辑区右上） ---- */
.find-panel {
  position: absolute; top: 8px; right: 12px; z-index: 30;
  width: min(620px, calc(100% - 24px));
  max-height: calc(100% - 16px); overflow-y: auto;
  display: flex; flex-direction: column; gap: 5px;
  padding: 8px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  box-shadow: var(--shadow-menu);
}
.find-cond { display: flex; align-items: center; gap: 4px; min-width: 0; }
/* 下拉统一走 naive AppSelect（components/native 的 NSelect）：调用方类名落在
 * .n-select 根上（Vue fallthrough），固定宽度/弹性仍由父级作用域给 */
.find-cond .find-conn { width: 50px; flex-shrink: 0; }
.find-cond .find-rule { width: 82px; flex-shrink: 0; }
/* 查找字段（IDEA 输入框形）：外框 + 内部无边框输入 + 内嵌控件（计数/Aa） */
.find-field {
  flex: 1; min-width: 120px;
  display: flex; align-items: center; gap: 4px;
  height: 28px; padding: 0 3px 0 7px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface);
}
.find-field:focus-within { outline: 2px solid rgba(0, 122, 255, 0.35); outline-offset: 0; }
.find-field .find-glass { width: 14px; height: 14px; color: var(--text2); flex-shrink: 0; }
.find-field input[type='text'] {
  flex: 1; min-width: 0; height: 100%;
  border: 0; padding: 0 2px;
  background: transparent; color: var(--text);
  font-size: var(--fs-m); user-select: text;
}
.find-field input[type='text']:focus { outline: none; }
/* 内嵌命中计数（IDEA：字段右端 i/n；零命中红字；扫描中呼吸） */
.find-count {
  color: var(--text2); font-size: var(--fs-s);
  flex-shrink: 0; white-space: nowrap; min-width: 12px; text-align: right;
}
.find-count.zero { color: #ff3b30; }
.find-count.scanning { animation: find-scanning 1.2s ease-in-out infinite; }
/* 「Aa」大小写切换（字段内嵌，IDEA 交互；激活蓝底白字） */
.find-inbtn {
  width: 22px; height: 22px; padding: 0; flex-shrink: 0;
  border: 1px solid transparent; border-radius: 5px;
  background: transparent; color: var(--text2);
  font-size: calc(var(--fs-s) + 1px); line-height: 1;
  cursor: pointer; user-select: none;
}
.find-inbtn:hover { background: var(--hover); color: var(--text); }
.find-inbtn.on { background: var(--find-blue); border-color: var(--find-blue); color: #fff; }
/* 字段外图标钮（↑ ↓ 高亮笔 关闭 / 附加行移除）：24 方形 hover 浮起 */
.find-icon-btn {
  width: 26px; height: 26px; padding: 0; flex-shrink: 0;
  display: inline-flex; align-items: center; justify-content: center;
  border: 1px solid transparent; border-radius: 6px;
  background: transparent; color: var(--text2);
  cursor: pointer;
}
.find-icon-btn svg { width: 15px; height: 15px; }
.find-icon-btn:hover:not(:disabled) { background: var(--hover); color: var(--text); }
.find-icon-btn:disabled { opacity: 0.4; cursor: default; }
.find-icon-btn.on { background: var(--find-blue); border-color: var(--find-blue); color: #fff; }
/* 大文件后台扫描进度行（2026-09-21 重做：替代原单行灰字呼吸提示——
 * spinner + 字节比例进度条 + 百分比 + 停止钮，扫描中一眼可辨） */
.find-progress { padding-top: 2px; border-top: 1px solid var(--border); }
.find-progress-head { display: flex; align-items: center; gap: 7px; }
.find-progress-spinner {
  width: 12px; height: 12px; flex-shrink: 0;
  border: 2px solid var(--border); border-top-color: var(--accent); border-radius: 6px;
  animation: find-spin .7s linear infinite;
}
@keyframes find-spin { to { transform: rotate(360deg); } }
.find-progress-label {
  color: var(--text); font-size: var(--fs-s); flex: 1; min-width: 0;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.find-progress-pct {
  color: var(--text); font-size: var(--fs-s); font-weight: 600; flex-shrink: 0;
}
.find-progress-stop {
  width: 20px; height: 20px; padding: 0; flex-shrink: 0;
  display: grid; place-items: center;
  border: 0; border-radius: 5px; background: transparent; color: var(--text2); cursor: pointer;
}
.find-progress-stop:hover { background: var(--hover); color: var(--text); }
.find-progress-stop svg { width: 14px; height: 14px; }
.find-progress-track {
  position: relative; margin-top: 5px; height: 3px;
  border-radius: 2px; background: var(--border); overflow: hidden;
}
/* 确定态：宽度 = 已扫字节/总字节（宿主 350ms/8192 行双闸上报） */
.find-progress-fill {
  height: 100%; border-radius: 2px; background: var(--accent);
  transition: width .25s ease;
}
/* 不定态（旧宿主无字节字段 / 首个进度未到）：30% 宽滑块往返 */
.find-progress-fill.indeterminate {
  position: absolute; left: 0; width: 30%;
  animation: find-slide 1.1s ease-in-out infinite;
}
@keyframes find-slide { 0% { left: -30%; } 100% { left: 100%; } }
/* 元信息行（状态 + 摘要 + 提示）：小字次级色 */
.find-meta {
  display: flex; flex-wrap: wrap; align-items: center; gap: 8px;
  padding-top: 2px; border-top: 1px solid var(--border);
}
.find-status { color: var(--text2); font-size: var(--fs-s); flex-shrink: 0; }
/* 扫描中（大文件后台查找）：呼吸提示，与状态文本共存不换布局 */
.find-status.scanning { animation: find-scanning 1.2s ease-in-out infinite; }
@keyframes find-scanning { 0%, 100% { opacity: 1; } 50% { opacity: 0.55; } }
.find-summary {
  color: var(--text2); font-size: var(--fs-s);
  min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.find-hint { margin-left: auto; color: var(--text2); font-size: var(--fs-s); flex-shrink: 0; }

/* 命中关键字词级高亮（旧编辑器 decorations className；行内全部出现处的关键字底色，
 * P4 默认开启——搜索即看见关键字在哪）。透明度需在当前行带/选区叠加下仍醒目 */
.find-word-hit { background: rgba(255, 193, 33, 0.55); border-radius: 2px; box-shadow: inset 0 0 0 1px rgba(255, 171, 64, 0.8); }
/* 当前命中行（大文件跳转落点）：更淡的行定位带，不与词级高亮争视觉 */
.find-line-current { background: transparent; box-shadow: inset 3px 0 0 rgba(255, 171, 64, 0.9); }

/* 鼠标悬停十字阴影（旧编辑器 decorations className）：消费交互蓝 --find-blue 透明度
 * 分层（行带 7% / 列格 13%，交叉格自然叠加至 ~19% 成"准星"），深浅主题随变量
 * 自动继承；透明度克制——在选区/查找命中（琥珀）叠加下可见但无色彩层级冲突。
 * .crosshair-line = 悬停行整行（isWholeLine）；.crosshair-col = 悬停列字符格（inline） */
.crosshair-line { background: color-mix(in srgb, var(--find-blue) 7%, transparent); }
.crosshair-col { background: color-mix(in srgb, var(--find-blue) 13%, transparent); border-radius: 1px; }

/* ---- P3 查找历史：「历史」折叠行 + 摘要 chips（点击回填条件组） ---- */
.find-history { display: flex; flex-direction: column; gap: 4px; }
.find-history-toggle {
  align-self: flex-start;
  border: 0; background: transparent; cursor: pointer; padding: 0;
  color: var(--text2); font-size: var(--fs-s);
}
.find-history-toggle:hover { color: var(--text); }
.find-history-chips { display: flex; flex-wrap: wrap; gap: 4px; }
.find-chip {
  max-width: 320px;
  border: 1px solid var(--border); border-radius: 10px;
  background: var(--surface); color: var(--text2);
  font-size: var(--fs-s); padding: 2px 10px; cursor: pointer;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.find-chip:hover { background: var(--hover); color: var(--text); border-color: var(--accent); }

/* 面板开合动效 */
.find-enter-active, .find-leave-active { transition: opacity 0.18s ease, transform 0.18s ease; }
.find-enter-from, .find-leave-to { opacity: 0; transform: translateY(-10px); }

/* ---- P3 Task 5：崩溃恢复横幅（非阻塞，琥珀色底，深浅主题同色可读） ---- */
.recovery-banner {
  display: flex; align-items: center; gap: 10px;
  flex-shrink: 0;
  padding: 6px 12px;
  background: #fff3cd;
  color: #7a5c00;
  border-bottom: 1px solid #f1d878;
  font-size: var(--fs-m);
}
.recovery-banner .recovery-text { flex: 1; min-width: 0; }

/* ---- P3 Task 6：大文件模式角标（编辑区左下浮层：模式提示 + 编辑此区域入口；
 * P4 移至左下，避开 IDEA 式查找浮层的右上位置） ---- */
.large-mode-bar {
  position: absolute; bottom: 12px; left: 14px; z-index: 20;
  display: flex; align-items: center; gap: 8px;
  padding: 4px 6px 4px 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  box-shadow: var(--shadow-menu);
  color: var(--text2);
  font-size: var(--fs-m);
}

/* 状态栏：大文件模式指示 */
.statusbar .sb-large { color: #c47f17; }
.statusbar .sb-column { color: #c47f17; }

/* 状态栏：M1 会议最小化内置项（会话进行中，点击回到工作台） */
.statusbar .sb-meeting { color: #d5474a; }
.statusbar .sb-idle-row { display: flex; gap: 16px; align-items: center; }

/* ---- P3 预览：Markdown 分屏面板（视觉基线 docs/prototype/md-preview.html） ---- */
/* 分栏 P3 v1 固定 50/50（editor-split 内左右各 flex:1，不做拖拽分隔条） */
.preview-pane {
  flex: 1; min-width: 0;
  border-left: 1px solid var(--border);
  background: var(--surface);
  overflow: hidden;
}
/* 预览全屏（应用内独占）：预览占满编辑区，编辑器（含分屏副视图）隐藏；
   EditorHost 用 display:none 而非 v-if——旧编辑器 实例不销毁，退出即恢复 */
.editor-split.preview-fullscreen > *:not(.preview-pane) { display: none; }
.editor-split.preview-fullscreen .preview-pane { flex: 1 1 100%; border-left: none; }
.preview-pane { position: relative; }
.preview-body {
  height: 100%;
  overflow-y: auto;
  padding: 28px 32px 80px;
  font-size: 13.5px;
  line-height: 1.6;
  color: var(--text);
  user-select: text; /* 预览正文可选中复制（全局 chrome 默认禁选） */
}
/* 版心：760px 居中（块级子元素统一收束） */
.preview-body > * { max-width: 760px; margin-left: auto; margin-right: auto; }
.preview-body h1 { font-size: 27px; font-weight: 700; letter-spacing: -0.3px; margin: 1.1em 0 0.5em; line-height: 1.25; }
.preview-body h2 { font-size: 21px; font-weight: 700; letter-spacing: -0.2px; margin: 1.3em 0 0.45em; padding-bottom: 0.22em; border-bottom: 1px solid var(--border); }
.preview-body h3 { font-size: 17px; font-weight: 600; margin: 1.1em 0 0.35em; }
.preview-body h4 { font-size: 14.5px; font-weight: 600; margin: 0.9em 0 0.3em; }
.preview-body h5, .preview-body h6 { font-size: 13.5px; font-weight: 600; margin: 0.8em 0 0.3em; }
.preview-body p { margin: 0.6em 0; }
.preview-body a { color: var(--accent); text-decoration: underline; text-underline-offset: 2px; }
.preview-body code {
  font-family: Consolas, 'Cascadia Mono', monospace;
  font-size: 0.9em;
  color: var(--accent);
  background: rgba(0, 122, 255, 0.09);
  border-radius: 4px;
  padding: 0.08em 0.36em;
}
.preview-body pre {
  background: var(--chrome);
  border: 1px solid var(--border);
  border-radius: 8px;
  margin: 0.9em 0;
  padding: 13px 15px;
  overflow-x: auto;
}
.preview-body pre code { background: transparent; color: var(--text); padding: 0; font-size: 12.5px; line-height: 1.6; }
.preview-body blockquote {
  background: rgba(0, 122, 255, 0.06);
  border: 1px solid rgba(0, 122, 255, 0.16);
  border-radius: 8px;
  padding: 0.55em 0.95em;
  color: var(--text2);
  margin: 0.9em 0;
}
.preview-body ul, .preview-body ol { padding-left: 1.55em; margin: 0.55em 0; }
.preview-body li { margin: 0.22em 0; }
/* Task 9：GFM 任务列表勾选框（marked v18 gfm:true 原生产出 <input disabled>，DOMPurify 放行） */
.preview-body input[type='checkbox'] {
  margin-right: 0.5em;
}
/* Task 9：嵌套列表折叠——点击有直属子列表的 li 本体折叠/展开 */
.preview-body li.collapsed > ul, .preview-body li.collapsed > ol { display: none; }
.preview-body table { width: 100%; margin: 0.9em 0; font-size: 13px; }
.preview-body th, .preview-body td { border: 1px solid var(--border); padding: 6px 11px; text-align: left; }
.preview-body th { font-weight: 600; background: var(--chrome); }
.preview-body hr { border: none; border-top: 1px solid var(--border); margin: 1.4em 0; }
.preview-body img {
  max-width: 100%;
  border: 1px solid var(--border);
  border-radius: 8px;
  display: block;
  margin: 0.9em auto;
}
/* 图片占位盒：远程（点击/自动加载）· 挂起（readImage 在途）· 错误（红） */
.preview-body .remote-img,
.preview-body .img-pending,
.preview-body .img-error {
  width: 200px;
  height: 120px;
  display: flex;
  align-items: center;
  justify-content: center;
  margin: 0.9em auto;
  font-size: 12px;
  color: var(--text2);
  background: var(--chrome);
  border: 1px dashed var(--border);
  border-radius: 8px;
}
.preview-body .remote-img { cursor: pointer; }
.preview-body .remote-img:hover { border-color: var(--accent); color: var(--accent); }
.preview-body .remote-img.loading { cursor: default; }
.preview-body .img-error {
  color: #d94849;
  border: 1px solid rgba(255, 59, 48, 0.4);
  background: rgba(255, 59, 48, 0.06);
}
.preview-body .preview-fatal { color: #d94849; font-size: 13px; }

/* ---- P4：SVG 预览（preview-kind svg；单图居中自适应，无版心收束/滚动） ---- */
.preview-svg {
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
}
/* 覆写 .preview-body > * 的 760px 版心收束：SVG 容器/图按可视区自适应 */
.preview-svg > * { max-width: 100% !important; max-height: 100%; }
.preview-svg img { max-width: 100%; max-height: 100%; border: 1px solid var(--border); border-radius: 8px; margin: 0 auto; }
.preview-svg .img-error { flex-shrink: 0; }

/* ---- P4：主区（工作区侧栏 + 编辑区并排，侧栏与标签栏同高） ---- */
.app-body { flex: 1; min-height: 0; display: flex; }
/* 行容器：侧栏 + 编辑主列并排（侧栏顶边与标签栏对齐，IDEA 面板语义） */
.editor-cols { flex: 1; min-height: 0; min-width: 0; display: flex; }
.editor-main { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; }

/* ---- P4：工作区侧栏（Folder as Workspace） ---- */
.workspace-pane {
  width: 240px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  background: var(--surface);
  border-right: 1px solid var(--border);
  min-height: 0;
}
.workspace-head {
  display: flex; align-items: center; gap: 6px;
  /* 高度跟随右侧 .tabbar-row（其内容撑 35px；此处 min-height 35 + 同 border 对齐） */
  min-height: 35px;
  padding: 0 8px 0 12px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
.workspace-root {
  flex: 1; min-width: 0;
  font-size: var(--fs-m); font-weight: 600;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.workspace-body {
  flex: 1; min-height: 0;
  overflow-y: auto;
  padding: 4px 0;
  user-select: none;
}
.ws-node {
  display: flex; align-items: center; gap: 4px;
  min-height: 24px; padding-right: 8px;
  font-size: var(--fs-m); color: var(--text);
  cursor: pointer;
  white-space: nowrap; overflow: hidden;
}
.ws-node:hover { background: var(--hover); }

/* 无根空态引导：文案 + 打开按钮（主区空态同款视觉语言） */
.ws-guide {
  flex: 1;
  display: flex; flex-direction: column; align-items: center; justify-content: center;
  gap: 14px;
  padding: 0 18px;
  text-align: center;
}
.ws-guide-text {
  color: var(--text2);
  font-size: var(--fs-m);
  line-height: 1.8;
  white-space: pre-line;
}
.ws-arrow {
  width: 14px; flex-shrink: 0;
  color: var(--text2); font-size: 10px;
  display: inline-flex; justify-content: center;
}
/* 文件类型图标（FileIcon.vue）：flex 子项占位不收缩，颜色由组件 inline 注入 */
.file-icon { flex-shrink: 0; }
.ws-name { overflow: hidden; text-overflow: ellipsis; }
.ws-status { padding: 8px 12px; color: var(--text2); font-size: var(--fs-s); }
.ws-error { color: #d94849; }

/* 工作区别名：头部 ⚙ 入口 + 设置对话框（P4 后迭代） */
.ws-head-gear {
  flex-shrink: 0;
  width: 22px; height: 22px; padding: 0;
  display: inline-flex; align-items: center; justify-content: center;
  border: none; border-radius: 5px;
  background: transparent; color: var(--text2);
  font-size: 14px; line-height: 1;
  cursor: pointer;
}
.ws-head-gear:hover { background: var(--hover); color: var(--text); }
.ws-alias-modal { width: 460px; }
.ws-alias-path {
  flex: 1; min-width: 0;
  font-size: var(--fs-s); color: var(--text2);
  user-select: text;
}
.ws-alias-input {
  flex: 1; min-width: 0; min-height: 28px; padding: 0 8px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface); color: var(--text);
  font-size: var(--ui-font-size);
  user-select: text;
}
.ws-alias-input:focus {
  outline: 2px solid rgba(0, 122, 255, 0.35);
  outline-offset: 0;
}
.ws-alias-reset { margin-right: auto; }

/* ---- P4：跨文件查找浮层（编辑区顶部居中卡片） ----
 * 浮层不占流内高度：编辑器不被推挤，卡片外的编辑区照常可点（layer 本身
 * 不可点击，原生命中会落到下面的编辑器）。视觉层级：surface 卡片 +
 * 阴影浮起；focus 环用 border + box-shadow（原生子集不画 outline）。 */
.sif-layer {
  position: absolute; inset: 0; z-index: 40;
  display: flex; justify-content: center; align-items: flex-start;
  padding: 10px 16px;
}
.sif-panel {
  display: flex; flex-direction: column; gap: 8px;
  width: min(560px, calc(100% - 8px));
  max-height: calc(100% - 4px);
  overflow: hidden;
  padding: 10px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 14px;
  box-shadow: var(--shadow-modal);
}
/* 搜索主行：输入与图标同处一个视觉面（参考设计的紧凑单条栏）。
 * focus-within 用 border + 3px 柔光环（原生子集不画 outline）。 */
.sif-bar {
  display: flex; align-items: center; gap: 2px;
  min-width: 0; min-height: 36px;
  padding: 3px 4px 3px 9px;
  background: var(--chrome);
  border: 1px solid var(--border);
  border-radius: 10px;
}
.sif-bar:focus-within {
  border-color: var(--find-blue);
  box-shadow: 0 0 0 3px rgba(53, 116, 240, 0.18);
}
.sif-glass {
  width: 16px; height: 16px; flex-shrink: 0;
  display: flex; align-items: center; justify-content: center;
  margin-right: 5px;
  color: var(--text2);
}
.sif-glass svg { width: 16px; height: 16px; }
.sif-bar input[type='text'] {
  flex: 1; min-width: 0; min-height: 28px;
  padding: 0 4px;
  border: 0; background: transparent;
  color: var(--text);
  font-size: var(--fs-m); user-select: text;
}
.sif-count {
  min-width: 18px; flex-shrink: 0;
  text-align: right;
  font-size: var(--fs-s); color: var(--text2);
}
.sif-tog,
.sif-ibtn {
  width: 26px; height: 26px; flex-shrink: 0;
  display: flex; align-items: center; justify-content: center;
  padding: 0; border: 1px solid transparent; border-radius: 6px;
  background: transparent; color: var(--text2);
  font-size: var(--fs-s); font-weight: 600;
  cursor: pointer;
}
.sif-tog-word { width: 34px; }
.sif-tog:hover,
.sif-ibtn:hover { background: var(--hover); color: var(--text); }
.sif-tog.on,
.sif-ibtn.on {
  background: var(--hover);
  border-color: var(--border);
  color: var(--find-blue);
}
.sif-ibtn svg { width: 15px; height: 15px; }
.sif-divider {
  width: 1px; height: 16px; margin: 0 3px; flex-shrink: 0;
  background: var(--border);
}
.sif-close {
  width: 26px; height: 26px; flex-shrink: 0;
  display: flex; align-items: center; justify-content: center;
  padding: 0; border: 0; border-radius: 6px;
  background: transparent; color: var(--text2);
  cursor: pointer;
}
.sif-close svg { width: 14px; height: 14px; }
.sif-close:hover { background: var(--hover); color: var(--text); }
.sif-scope {
  display: flex; align-items: center; gap: 8px;
  min-width: 0; min-height: 24px;
  padding: 0 2px;
}
.sif-scope-chip {
  display: flex; align-items: center; gap: 5px;
  min-width: 0; max-width: 55%;
  min-height: 24px; padding: 0 7px;
  border: 1px solid transparent; border-radius: 7px;
  background: transparent; color: var(--text2);
  font-size: var(--fs-s);
  cursor: pointer;
}
.sif-scope-chip:hover { background: var(--hover); color: var(--text); }
.sif-scope-chip.on { background: var(--hover); color: var(--text); }
.sif-scope-chip > svg { width: 14px; height: 14px; flex-shrink: 0; }
.sif-scope-caret { width: 12px; height: 12px; flex-shrink: 0; }
.sif-scope-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sif-filter-chip {
  flex-shrink: 0; max-width: 30%;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  color: var(--text2); font-size: var(--fs-s);
}
.sif-status {
  flex: 1; min-width: 0;
  text-align: right;
  font-size: var(--fs-s); color: var(--text2);
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.sif-scope-edit { display: flex; gap: 6px; min-width: 0; }
.sif-subfield {
  display: flex; align-items: center; gap: 4px;
  flex: 1; min-width: 0;
  min-height: 30px; padding: 2px 4px 2px 8px;
  background: var(--chrome);
  border: 1px solid var(--border); border-radius: 8px;
}
.sif-subfield-dir { flex: 1.5; }
.sif-subfield:focus-within { border-color: var(--find-blue); }
.sif-sublead { flex-shrink: 0; color: var(--text2); font-size: var(--fs-s); }
.sif-subfield input[type='text'] {
  flex: 1; min-width: 0; min-height: 24px;
  padding: 0 2px; border: 0; background: transparent;
  color: var(--text); font-size: var(--fs-s); user-select: text;
}
.sif-empty {
  padding: 16px 12px;
  text-align: center;
  font-size: var(--fs-m); color: var(--text2);
  background: var(--chrome);
  border: 1px solid var(--border); border-radius: 8px;
}
.sif-results {
  flex: 1 1 auto; min-height: 0;
  max-height: 300px;
  overflow-y: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
}
.sif-file + .sif-file { border-top: 1px solid var(--border); }
.sif-file-head {
  display: flex; align-items: center; gap: 8px;
  padding: 5px 10px;
  font-size: var(--fs-m); font-weight: 600; color: var(--text);
  background: var(--chrome);
  position: sticky; top: 0;
}
.sif-file-name {
  flex: 1; min-width: 0;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.sif-file-dir {
  flex-shrink: 1; min-width: 0; max-width: 45%;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  color: var(--text2); font-size: var(--fs-s); font-weight: 400;
}
.sif-file-count {
  margin-left: auto;
  color: var(--text2); font-size: var(--fs-s); font-weight: 400; flex-shrink: 0;
}
.sif-hit {
  display: flex; align-items: flex-start; gap: 10px;
  padding: 3px 10px 3px 12px;
  font-size: var(--fs-m);
  cursor: pointer;
  color: var(--text2);
}
.sif-hit:hover { background: var(--hover); }
.sif-line {
  width: 44px; flex-shrink: 0;
  text-align: right;
  font-family: Consolas, monospace; font-size: var(--fs-s);
  color: var(--text2);
}
.sif-text {
  flex: 1; min-width: 0;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  color: var(--text);
}
.sif-text mark { background: rgba(255, 193, 33, 0.42); color: inherit; border-radius: 2px; }

/* ---- P4：运行命令对话框 ---- */
.run-modal { width: 520px; }
.run-input {
  flex: 1; min-width: 0; min-height: 28px; padding: 0 8px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface); color: var(--text);
  font-family: Consolas, monospace; font-size: var(--fs-m); user-select: text;
}
.run-input:focus {
  outline: 2px solid rgba(0, 122, 255, 0.35);
  outline-offset: 0;
}
.run-hint { margin: 8px 0 0; color: var(--text2); font-size: var(--fs-s); line-height: 1.6; }
.run-history { margin-top: 10px; display: flex; flex-direction: column; gap: 4px; }

/* ---- P4.1：现代化消息弹窗（替换原生 alert/confirm，视觉对齐 modal 家族） ---- */
.msgbox-overlay {
  position: fixed; inset: 0; z-index: 200; /* 高于 modal-overlay(150)：设置面板内弹出的提示压住面板 */
  display: flex; align-items: flex-start; justify-content: center;
  padding-top: var(--dialog-top); /* 与 modal 家族同规范：顶部锚定不遮中央内容 */
  background: rgba(0, 0, 0, 0.36);
}
.msgbox {
  width: 400px; max-width: calc(100vw - 64px);
  display: flex; flex-direction: column;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 14px;
  box-shadow: var(--shadow-modal);
  overflow: hidden;
}
.msgbox-main { display: flex; align-items: flex-start; gap: 14px; padding: 22px 20px 16px 22px; }
.msgbox-icon {
  width: 38px; height: 38px; border-radius: 19px;
  display: flex; align-items: center; justify-content: center;
  flex-shrink: 0;
}
.msgbox-icon svg { width: 21px; height: 21px; }
.msgbox-icon.info { background: rgba(128, 128, 138, 0.12); color: var(--text); }
.msgbox-icon.success { background: rgba(52, 199, 89, 0.13); color: #2ea84f; }
.msgbox-icon.warn { background: rgba(196, 127, 23, 0.13); color: #c47f17; }
.msgbox-icon.error { background: rgba(255, 59, 48, 0.1); color: #ff3b30; }
.msgbox-text { flex: 1; min-width: 0; padding-top: 1px; }
.msgbox-text h2 { font-size: calc(var(--ui-font-size) + 1px); font-weight: 600; margin: 0 0 4px; }
.msgbox-text p {
  font-size: var(--ui-font-size); line-height: 1.55; color: var(--text2);
  white-space: pre-wrap;
  max-height: 40vh; overflow-y: auto;
  user-select: text; /* 错误详情可选中复制 */
}
.msgbox-footer { display: flex; justify-content: flex-end; gap: 10px; padding: 4px 18px 16px; }

/* 进出场：遮罩淡入淡出 + 卡片缩放弹入（cubic-bezier 快进缓停） */
.msgbox-enter-active { transition: opacity 0.16s ease; }
.msgbox-leave-active { transition: opacity 0.12s ease; }
.msgbox-enter-from, .msgbox-leave-to { opacity: 0; }
.msgbox-enter-active .msgbox { transition: transform 0.22s cubic-bezier(0.2, 0, 0, 1); }
.msgbox-enter-from .msgbox { transform: scale(0.92) translateY(10px); }
.msgbox-leave-active .msgbox { transition: transform 0.12s ease; }
.msgbox-leave-to .msgbox { transform: scale(0.97) translateY(6px); }

/* ---- 首屏过渡（2026-10-23）----
 * 窗口在首帧合成前保持隐藏；reveal 时整屏先落「品牌底 + 标记」，随后由宿主
 * 阶梯投递 opacity 淡出（QuickJS 无定时器，动效不能由 JS 自驱）。底色 = --chrome，
 * 与建窗清屏色同源：窗口首现、系统纠正尺寸补清屏、veil 三者在像素上无跳变。
 * z-index 高于消息弹窗（200）：启动期任何浮层都不能先于品牌画面出现。---- */
.boot-veil {
  position: fixed;
  inset: 0;
  z-index: 300;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--chrome);
}
.boot-lockup { display: flex; align-items: center; gap: 14px; }
.boot-mark {
  width: 56px;
  height: 56px;
  border-radius: 13px;
  background: #ff6b45;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}
.boot-mark svg { width: 56px; height: 56px; }
.boot-word { display: flex; flex-direction: column; gap: 4px; }
.boot-name { font-size: 20px; font-weight: 600; color: var(--text); }
.boot-hint { font-size: var(--fs-s); color: var(--text2); }

/* ---- P4：打印视图（仅 @media print 可见；打印 = 文件名标题 + 等宽正文） ---- */
.print-root { display: none; }
.print-root h1 { font-size: 16px; margin: 0 0 12px; }
.print-root pre {
  white-space: pre-wrap;
  font-family: Consolas, monospace;
  font-size: 11px;
  line-height: 1.45;
}
@media print {
  /* 隐藏全部屏幕 chrome，仅保留打印视图 */
  .titlebar, .tabbar-row, .find-panel, .sif-panel, .statusbar,
  .workspace-pane, .recovery-banner, .editor-area, .modal-overlay, .msgbox-overlay,
  .boot-veil {
    display: none !important;
  }
  .app-body { display: none !important; }
  html, body, #app { height: auto; overflow: visible; }
  body { background: #fff; color: #000; }
  .app-shell { height: auto; overflow: visible; }
  .print-root { display: block; }
}

/* ---- 关于对话框（内存监控表） ---- */
.modal-about { width: 460px; }
.about-desc { color: var(--text2); font-size: var(--fs-s); padding-top: 2px; }
.about-mem-table {
  width: 100%; margin-top: 8px;
  font-size: var(--ui-font-size);
}
.about-mem-table th,
.about-mem-table td { padding: 6px 8px; text-align: left; border-bottom: 1px solid var(--border); }
.about-mem-table th { color: var(--text2); font-weight: 600; font-size: var(--fs-s); }
.about-mem-table .num { text-align: right; }
.about-mem-table tr.total td { font-weight: 600; border-top: 1px solid var(--border); }
.about-mem-table .mem-error { color: var(--text2); text-align: center; padding: 14px 0; }
/* AppInput（ui/src/components/AppInput.vue）：项目统一输入框（n-input 同形）。
 * 边框/状态画在 wrapper（.app-input__box），内层 input 裸奔只管文字；
 * 聚焦/错误/禁用态：聚焦用 `:focus-within`（宿主解析期按焦点节点回注祖先——
 * 已在 find-field/sif-bar 上验证），不依赖 JS 的 @focus（宿主的焦点是 Rust 侧
 * FormState，不派发 DOM 事件）。焦点环用 border + box-shadow——原生子集不画 outline。
 * V 线法则：弹性行内布局由 wrapper 的 .ai-grow 锁死确定 basis 120px——
 * 可打字 input 禁止 flex:1 1 0（文字测量被打没：占位符消失、无法输入）。 */
.app-input { display: block; min-width: 0; }
.app-input.ai-block { width: 100%; }
.app-input.ai-grow { flex: 1 1 120px; min-width: 0; width: auto; }
.app-input__box {
  display: flex; align-items: center; gap: 6px;
  min-height: 28px; padding: 0 9px;
  border: 1px solid var(--border); border-radius: 6px;
  background: var(--surface);
}
.app-input:focus-within .app-input__box {
  border-color: rgba(0, 122, 255, 0.55);
  box-shadow: 0 0 0 3px rgba(0, 122, 255, 0.18);
}
.app-input.is-error .app-input__box { border-color: #e06c75; }
.app-input.is-error:focus-within .app-input__box {
  border-color: #e06c75;
  box-shadow: 0 0 0 3px rgba(224, 108, 117, 0.18);
}
.app-input.is-disabled .app-input__box { background: var(--chrome); }
.app-input__inner {
  flex: 1 1 auto; min-width: 0; height: 26px; padding: 0;
  border: 0; outline: none; background: transparent; color: var(--text);
  font-family: inherit; font-size: var(--ui-font-size); user-select: text;
}
.app-input__side {
  display: flex; align-items: center; flex-shrink: 0;
  color: var(--text2); font-size: var(--fs-s);
}
.app-input__clear { cursor: pointer; }
.app-input__clear:hover { color: var(--text); }
.app-input__error { margin-top: 4px; color: #e06c75; font-size: var(--fs-s); user-select: text; }
/* AppSelect = naive NSelect（components/native 出口，2026-10-31 起全仓无原生
 * select 元素）：盒度量/配色由 naive 的 --n-* 变量供给（native-naive.tbl），这里
 * 只保留布局壳语义——弹性行内由调用方类 .ai-grow 锁 basis，固定宽度写在父级
 * 作用域（.find-cond .find-conn/.find-rule）。 */
.n-select.ai-grow { flex: 1 1 200px; min-width: 0; width: auto; }

/* 浮层悬浮阴影（2026-10-31 菜单批）：naive 缺省的 popover 阴影（多层黑）在
 * 暗色壳上弱到不可见（实测面板右缘外仅 ~3% 压暗），select 菜单族更是一条
 * box-shadow 声明都没有。作者层按应用自己的悬浮设计令牌 --shadow-menu 统一
 * 两族（与查找面板同 elevation），dark/light 各自走 token 值。 */
.n-dropdown-menu,
.n-base-select-menu {
  box-shadow: var(--shadow-menu);
}

/* 选项悬浮/选中高亮（2026-10-31 菜单批）：naive 的这些底色画在 **::before**
 * （inset 圆角胶囊），伪元素规则在提取期被剔除 ⇒ tbl 只有文字色规则、
 * --pending/--selected 类挂上后底色无从渲染（用户报「鼠标悬浮变色未实现」的
 * 根因）。作者层以元素底色等价兜底，变量仍随 naive 主题走；变量名按组件族
 * 各自的口径（dropdown 用 -hover/-active，select-menu 用 -pending/-active/
 * -active-pending）。 */
.n-dropdown-menu .n-dropdown-option-body--pending {
  background-color: var(--n-option-color-hover);
}
.n-dropdown-menu .n-dropdown-option-body--active {
  background-color: var(--n-option-color-active);
}
.n-base-select-menu .n-base-select-option--pending {
  background-color: var(--n-option-color-pending);
}
.n-base-select-menu .n-base-select-option--selected {
  background-color: var(--n-option-color-active);
}
.n-base-select-menu .n-base-select-option--selected.n-base-select-option--pending {
  background-color: var(--n-option-color-active-pending);
}
</style>
