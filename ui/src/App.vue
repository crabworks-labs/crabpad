<script setup lang="ts">
/** P2 主界面：标题栏（拖动/窗口控制）+ 菜单栏 + 标签栏 + Monaco 编辑器 + 状态栏
 * + 设置对话框 + 多条件查找面板；全局快捷键集中于本组件且由 settings.keys
 * 键位表驱动（P2 Task 5：可自定义、settingsLoaded 后响应式重绑；Ctrl+= / Ctrl+- 字号
 * 增减为固定键位），查找键位在捕获期拦截切换面板（P2 Task 6），桥消息接线见
 * onHostMessage；P2 Task 3：自动保存定时器（会话快照 + 脏文件写回）；
 * P2 Task 4：格式化回包写回当前标签；P3：深浅主题（theme → html[data-theme]）。
 * 启动加载画面统一由宿主原生 splash 承担（单一加载层），本组件就绪后发 ready。 */

import { computed, onBeforeUnmount, onMounted, ref, watch, watchEffect } from 'vue'
import EditorHost from './components/EditorHost.vue'
import FindPanel from './components/FindPanel.vue'
import MenuBar from './components/MenuBar.vue'
import PreviewPane from './components/PreviewPane.vue'
import SettingsDialog from './components/SettingsDialog.vue'
import StatusBar from './components/StatusBar.vue'
import TabBar from './components/TabBar.vue'
import {
  onHostMessage,
  sendBackupSave,
  sendFileOpen,
  sendFileSave,
  sendRecentFiles,
  sendReady,
  sendSessionSave,
  sendSettingsGet,
  sendWindowDrag,
  sendWindowMax,
  sendWindowMin,
} from './bridge/client'
import { matchesBinding } from './keys'
import { loadMonaco } from './monaco'
import RecoveryBanner from './components/RecoveryBanner.vue'
import { useDocuments } from './stores/documents'
import { useSettings } from './stores/settings'
import { useUi } from './stores/ui'

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

/* ---- 启动就绪信号（单一加载画面方案）：加载层统一由宿主原生 splash 承担
 * （WebView 隐藏孵化中，前端不渲染自己的加载层）；Monaco 单例装载完成 &&
 * 首个编辑器实例就绪（EditorHost ready，失败亦放行）后才发 ready —— 宿主
 * 收到即结束外层加载、显示 WebView，用户视角：原生加载画面 → 完整主界面 ---- */
const monacoReady = ref(false)
const editorReady = ref(false)
let shellReadySent = false

function onEditorReady(): void {
  editorReady.value = true
}

watch([monacoReady, editorReady], ([m, e]) => {
  if (m && e && !shellReadySent) {
    shellReadySent = true
    sendReady()
  }
})

function onDragStart(): void {
  sendWindowDrag()
}

/** 标题栏关闭：先落会话快照再关窗（菜单「退出」同走 docs.closeAllForExit） */
function requestClose(): void {
  docs.closeAllForExit()
}

/* ---- 自动保存定时器：每间隔 tick = (a) 会话快照落盘（崩溃恢复依据）
 * (b) 脏且已有路径的标签先写崩溃备份（P3 Task 5，先于 fileSave——若在备份后
 *     写盘前崩溃，下次启动可检出 bak 新于文件并提示恢复）再 fileSave 写回；
 * 未保存标签（无路径）仅靠快照覆盖 ---- */
let autosaveTimer: number | undefined

function autosaveTick(): void {
  const payload = docs.toSessionPayload()
  sendSessionSave(payload.tabs, payload.active)
  const dirtyTabs = payload.tabs.filter((t) => t.dirty && t.path !== null)
  if (dirtyTabs.length > 0) {
    sendBackupSave(dirtyTabs.map((t) => ({ path: t.path as string, text: t.text })))
  }
  for (const t of dirtyTabs) {
    sendFileSave(t.path as string, t.text, t.encoding !== '' ? t.encoding : undefined)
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
 * 全部组件走 CSS 变量自动继承；Monaco 侧主题在 EditorHost 同步） */
watchEffect(() => {
  document.documentElement.dataset.theme = settings.editor.theme
})

/** 无 path = 宿主弹系统打开对话框 */
function openFile(): void {
  sendFileOpen()
}

/** P3：预览分屏条件 = 开关开启 && 当前标签为 Markdown（否则全幅编辑器；
 * 非 Markdown 标签下开关状态保留，切回即恢复分屏） */
const previewOn = computed(() => ui.previewVisible && docs.activeTab?.format === 'Markdown')

/** 查找键位捕获期拦截（P2 Task 6）：编辑器持焦时 Ctrl+F 先被 Monaco 内置查找消费，
 * 故在 window 捕获期拦下（阻断 Monaco 与本组件冒泡分发）切换多条件查找面板；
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

/** 全局快捷键唯一入口（EditorHost 不注册 Monaco addCommand，避免双发）。
 * 键位来自 settings.keys（设置面板可改，响应式即时生效）；模态对话框打开期间不触发 */
function onKeydown(ev: KeyboardEvent): void {
  if (ev.defaultPrevented || ui.settingsOpen) return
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
  } else if (matchesBinding(keys.formatJson, ev)) {
    ev.preventDefault()
    docs.formatActive('json', 'format')
  } else if (matchesBinding(keys.formatSql, ev)) {
    ev.preventDefault()
    docs.formatActive('sql', 'format')
  } else if (matchesBinding(keys.formatMd, ev)) {
    ev.preventDefault()
    docs.formatActive('markdown', 'format')
  } else if (matchesBinding(keys.preview, ev)) {
    ev.preventDefault() // P3：Markdown 预览分屏开关（仅 Markdown 标签生效）
    ui.togglePreview()
  } else if (matchesBinding(keys.settings, ev)) {
    ev.preventDefault()
    ui.openSettings()
  } else if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.code === 'Equal') {
    ev.preventDefault() // 字号增大（固定键位 Ctrl+=，非键位表项）
    settings.bumpFontSize(1)
  } else if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && ev.code === 'Minus') {
    ev.preventDefault() // 字号减小（固定键位 Ctrl+-）
    settings.bumpFontSize(-1)
  }
}

/** fileIOError 的 op → 动词（P3 Task 6 扩展 readLines/search/slice） */
function ioOpLabel(op: string): string {
  const labels: Record<string, string> = {
    open: '打开',
    saveAs: '另存',
    readLines: '读取',
    search: '查找',
    slice: '切片保存',
  }
  return labels[op] ?? '保存'
}

onHostMessage((msg) => {
  switch (msg.t) {
    case 'fileOpened':
      void docs.openFromHost(msg)
      break
    case 'fileLarge':
      void docs.openLargeFromHost(msg)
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
    case 'fileIOError':
      window.alert(`文件${ioOpLabel(msg.op)}失败：${msg.error}`)
      break
    case 'settingsLoaded':
      useSettings().applyEditor(msg.editor)
      break
    case 'sessionRestore':
      if (msg.session !== null) void docs.restoreFromSession(msg.session)
      break
    case 'formatted':
      docs.handleFormatted(msg)
      break
    case 'recentFiles':
      docs.setRecentFiles(msg.files)
      break
    case 'fileOpenCancelled':
      break // 用户取消对话框，静默
    case 'recoveryCandidates':
      docs.setRecoveryCandidates(msg.files.map((f) => f.path))
      break
    case 'backupContent':
      if (msg.error !== undefined) window.alert(`恢复备份失败（${msg.path}）：${msg.error}`)
      else docs.applyBackup(msg.path, msg.text)
      break
    default:
      break // init/echoReply：P0 兼容消息，暂不处理
  }
})

onMounted(() => {
  window.addEventListener('keydown', onFindKeyCapture, true) // 捕获期：先于 Monaco 内置 Ctrl+F
  window.addEventListener('keydown', onKeydown)
  restartAutosave()
  // ready 不在此发：见上方「启动就绪信号」——待 Monaco+编辑器就绪后统一发送
  sendSettingsGet()
  sendRecentFiles() // 预热最近文件列表（文件菜单展开时还会刷新）
  void loadMonaco()
    .then(() => {
      monacoReady.value = true
    })
    .catch((err: unknown) => {
      // 失败也放行加载层（EditorHost 侧同样兜底 emit ready），后续文件打开再报错
      console.error('[monaco] 装载失败', err)
      monacoReady.value = true
    })
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onFindKeyCapture, true)
  window.removeEventListener('keydown', onKeydown)
  if (autosaveTimer !== undefined) window.clearInterval(autosaveTimer)
})
</script>

<template>
  <div class="app-shell">
    <header class="titlebar">
      <span class="title">CrabPad</span>
      <MenuBar @open-settings="ui.openSettings()" />
      <div class="drag-region" @mousedown="onDragStart"></div>
      <div class="window-controls">
        <button title="最小化" @click="sendWindowMin()">&#x2013;</button>
        <button title="最大化/还原" @click="sendWindowMax()">&#x25A1;</button>
        <button title="关闭" class="close" @click="requestClose()">&#x2715;</button>
      </div>
    </header>

    <div class="editor-area">
      <TabBar v-if="docs.tabs.length > 0" />
      <RecoveryBanner v-if="docs.recoveryCandidates.length > 0" />
      <Transition name="find">
        <FindPanel v-if="ui.findPanelVisible" />
      </Transition>
      <div class="editor-stack">
        <!-- P3 Task 6：大文件模式角标（只读窗口 + 「编辑此区域」入口） -->
        <div v-if="docs.activeTab?.large" class="large-mode-bar">
          <span>大文件 · 只读窗口</span>
          <button type="button" class="btn" @click="docs.editLargeRegion()">编辑此区域</button>
        </div>
        <div class="editor-split">
          <EditorHost @ready="onEditorReady" />
          <!-- P3：Markdown 预览分屏（editor-split 内左右各 flex:1，固定 50/50） -->
          <PreviewPane v-if="previewOn" />
        </div>
        <div v-if="docs.tabs.length === 0" class="main-area">
          <span>暂无打开的文件</span>
          <button class="primary" @click="openFile">打开文件</button>
        </div>
      </div>
    </div>

    <StatusBar />

    <SettingsDialog v-if="ui.settingsOpen" />
  </div>
</template>
