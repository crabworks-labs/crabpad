<script setup lang="ts">
/** Monaco 宿主：单编辑器实例 + 激活标签 model 切换 + 光标采集 + ready 上报
 * + 设置实时应用（字体/字号/行间距，P2 Task 5）+ 滚动比例采集（P3 预览同步）
 * + Monaco 主题跟随 settings（P3 深浅主题）+ 截图粘贴成文件（P3：Markdown 标签内
 * 拦截 image/* 剪贴板 → 宿主落盘 assets/ → 光标处插入 ![截图](相对路径)）。
 * P4：同文件双视图分屏（ui.splitView → 副编辑器实例，同一 model 独立滚动/视口，
 * 主编辑器保持 documents.editor 引用职责：格式化写回/查找面板定位）。
 * Ctrl+S 等全局快捷键统一在 App.vue 的 window keydown 处理；本组件仅注册 Ctrl+F
 * 覆盖 Monaco 内置查找（P3 查找接管：内置部件不再弹出，改开多条件查找面板）。 */

import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { onHostMessage, sendImagePaste } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { tf } from '../i18n'
import { alertBox } from '../msgbox'
import { loadMonaco } from '../monaco'
import { previewKind } from '../preview'
import { useDocuments } from '../stores/documents'
import { cjkFamilyCss, useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

const emit = defineEmits<{ ready: [] }>()

/** Monaco 字体栈：等宽字体 + CJK 双名回退 + monospace 兜底。
 * ASCII 取所选等宽字体（步进一致——非等宽字体在 Monaco 等宽网格下字间距/空格
 * 宽度会不均）；中文字形回退用户所选中文字体——中文系统家族名注册为本地化中文名，
 * 英文名匹配不到，故 cjkFamilyCss 产出「英文名, '中文名'」双名携带（任一命中即生效）；
 * 未覆盖字形再兜底 monospace。
 * 前提契约：全局 * 规则不得携带 font-family（见 styles.css），否则阻断本栈经
 * .view-lines → .view-line 的继承链，编辑器字体设置将静默失效。 */
function fontCss(family: string): string {
  return `${family}, ${cjkFamilyCss(settings.editor.cjkFontFamily)}, monospace`
}
const docs = useDocuments()
const settings = useSettings()
const ui = useUi()

/** P4 单行 JSON 不折行：压缩/转义产物为超长单行，即便自动换行开启也保持横向一行
 * （选中/复制即一整行，不被折成多个视觉行）。activeSingleLine 由当前 model 内容
 * 事件驱动（内容增删行时重算），格式化回写（压缩⇄美化）自动切换折行形态。 */
const activeSingleLine = ref(false)
let lineCountSub: MonacoDisposable | null = null

/** 依据当前激活标签重算单行标志，并 (re)挂内容监听（切标签/换 model 时调用） */
function refreshSingleLine(): void {
  const m = docs.activeTab?.model ?? null
  activeSingleLine.value = m !== null && m.getLineCount() === 1
  if (lineCountSub !== null) lineCountSub.dispose()
  lineCountSub = m === null
    ? null
    : m.onDidChangeContent(() => {
        activeSingleLine.value = m.getLineCount() === 1
      })
}

/** P4 有效换行：列模式强制 off（逻辑列=视觉列）；单行 JSON 强制 off（见上）；
 * 其余随用户设置。 */
function effectiveWrap(): 'on' | 'off' {
  if (settings.editor.columnMode) return 'off'
  if (!settings.editor.wordWrap) return 'off'
  if (activeSingleLine.value && docs.activeTab?.format === 'JSON') return 'off'
  return 'on'
}

const container = ref<HTMLElement | null>(null)
let editor: MonacoStandaloneCodeEditor | null = null
let monacoApi: MonacoApi | null = null

onMounted(async () => {
  let monaco: MonacoApi
  try {
    monaco = await loadMonaco()
  } catch (err) {
    console.error('[monaco] 装载失败，编辑器不可用', err)
    emit('ready') // 失败也放行，避免启动加载层永久停留
    return
  }
  if (!container.value) return
  monacoApi = monaco
  editor = monaco.editor.create(container.value, {
    model: null,
    fontFamily: fontCss(settings.fontFamily),
    fontSize: settings.fontSize,
    lineHeight: Math.round(settings.fontSize * settings.lineHeight),
    automaticLayout: true,
    minimap: { enabled: false },
    scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10 },
    contextmenu: false, // 禁内置英文右键菜单，右键经容器 contextmenu 事件走自定义菜单（i18n）
    wordWrap: effectiveWrap(),
    columnSelection: settings.editor.columnMode,
    bracketPairColorization: { enabled: settings.editor.rainbowBrackets },
  })
  // P3 深浅主题：持久化主题在建实例后立即应用（默认 vs 仅闪现于深色用户首帧）
  monaco.editor.setTheme(settings.editor.theme === 'dark' ? 'vs-dark' : 'vs')
  // P3 查找接管：addCommand 覆盖 Monaco 内置 Ctrl+F（内置查找部件不再弹出）改开
  // 多条件查找面板。已知取舍：addCommand 不感知自定义键位——用户把 find 改绑其他键后
  // Ctrl+F 仍会打开面板（Monaco 仅吞注册过的组合键；改绑键位由 App.vue 捕获期分发）。
  editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyF, () => ui.openFindPanel())
  editor.updateOptions({ readOnly: docs.activeTab?.large === true }) // P3 Task 6 大文件只读
  editor.setModel(docs.activeTab?.model ?? null)
  refreshSingleLine() // 初始标签的单行监听（后续切换由 model watch 驱动）
  editor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
  editor.onDidScrollChange(onEditorScroll) // P3：预览滚动同步 + 大文件滚动驱动换窗
  docs.setEditor(editor) // 格式化写回时保持光标位置（documents store 消费）
  container.value.addEventListener('paste', onPaste)
  offHostMessages = onHostMessage(onHostMsg)
  emit('ready')
})

/** P3 滚动监听（双职责）：
 * 1) 编辑器 → 预览同步：仅预览开启且 Markdown，比例节流推送（100ms + 微差忽略；
 *    无溢出/回声不推送，PreviewPane 反向守卫共同防回环）
 * 2) 大文件滚动驱动换窗：当前大文件标签时，可视行接近窗口边界 → 自动请求
 *    相邻窗口（ensureVisibleWindow 内部含 pending 互斥与 200 行守卫阈值） */
let previewScrollTimer: number | undefined
let pendingRatio = 0
let lastPushedRatio = -1
let largeScrollTimer: number | undefined

function onEditorScroll(e: { scrollTop: number }): void {
  const tab = docs.activeTab
  const editor = docs.editor
  if (editor === null) return
  // 大文件：滚动驱动换窗（80ms 节流，读取可视行范围）
  if (tab !== null && tab.large === true) {
    if (largeScrollTimer !== undefined) return
    largeScrollTimer = window.setTimeout(() => {
      largeScrollTimer = undefined
      const cur = docs.editor
      if (cur === null || docs.activeTab?.large !== true) return
      const ranges = cur.getVisibleRanges()
      const first = ranges[0]
      if (first === undefined) return
      docs.ensureVisibleWindow(first.startLineNumber, first.endLineNumber)
    }, 80)
    return
  }
  // 预览滚动同步（Markdown；SVG 单图无溢出，PreviewPane 守卫天然跳过）
  if (!ui.previewVisible || previewKind(tab) !== 'markdown') return
  const sh = editor.getScrollHeight()
  const vh = editor.getLayoutInfo().height
  if (sh - vh <= 0) return // 编辑器无溢出不同步
  const ratio = e.scrollTop / (sh - vh)
  if (Math.abs(ratio - pendingRatio) < 0.002) return
  pendingRatio = ratio
  if (previewScrollTimer !== undefined) return
  previewScrollTimer = window.setTimeout(() => {
    previewScrollTimer = undefined
    if (Math.abs(pendingRatio - lastPushedRatio) < 0.002) return
    lastPushedRatio = pendingRatio
    ui.previewScrollRatio = pendingRatio
  }, 100)
}

// sync：closeTab 摘除标签后立即切走 model，再 dispose 旧 model；
// 换 model 同步重挂单行监听（P4 单行 JSON 不折行的内容事件源）
watch(
  () => docs.activeTab?.model ?? null,
  (m) => {
    editor?.setModel(m)
    secondaryEditor?.setModel(m)
    refreshSingleLine()
  },
  { flush: 'sync' },
)

// P3 Task 6：大文件标签切入时编辑器转只读（large 标签创建后不变，激活切换驱动）
watch(
  () => docs.activeTab,
  (tab) => {
    const ro = tab?.large === true
    editor?.updateOptions({ readOnly: ro })
    secondaryEditor?.updateOptions({ readOnly: ro })
  },
)

// 设置实时生效（P2 Task 5 设置面板 live 预览）：字体（含中文回退）/字号/行间距变更即刻刷 Monaco
watch(
  () => [settings.fontFamily, settings.editor.cjkFontFamily, settings.fontSize, settings.lineHeight] as const,
  ([fontFamily, , fontSize, lineHeight]) => {
    const opts = {
      fontFamily: fontCss(fontFamily),
      fontSize,
      lineHeight: Math.round(fontSize * lineHeight),
    }
    editor?.updateOptions(opts)
    secondaryEditor?.updateOptions(opts)
  },
)

// P4 列模式/自动换行（含单行 JSON 抑制）：双实例同步（columnSelection 与 readOnly
// 正交；切换保留光标与选区——Monaco 既有行为）
watch(
  () => [settings.editor.columnMode, settings.editor.wordWrap, activeSingleLine.value, docs.activeTab?.format] as const,
  ([columnMode]) => {
    const opts = { columnSelection: columnMode, wordWrap: effectiveWrap() }
    editor?.updateOptions(opts)
    secondaryEditor?.updateOptions(opts)
  },
)

// 彩虹括号实时开关（双实例同步；仅对有括号文法的语言生效）
watch(
  () => settings.editor.rainbowBrackets,
  (on) => {
    const opts = { bracketPairColorization: { enabled: on } }
    editor?.updateOptions(opts)
    secondaryEditor?.updateOptions(opts)
  },
)

/* ---- P4 同文件双视图分屏：ui.splitView → 副编辑器实例（同一 model，独立视口/滚动；
 * Ctrl+F 接管与主一致；光标上报双实例并接（焦点侧最后触发）；
 * 主编辑器保持 documents.editor 职责不变 ---- */

const secondaryContainer = ref<HTMLElement | null>(null)
let secondaryEditor: MonacoStandaloneCodeEditor | null = null

watch(
  () => ui.splitView,
  async (on) => {
    if (on) {
      await nextTick()
      const m = monacoApi
      if (m === null || secondaryContainer.value === null) return
      secondaryEditor = m.editor.create(secondaryContainer.value, {
        model: docs.activeTab?.model ?? null,
        fontFamily: fontCss(settings.fontFamily),
        fontSize: settings.fontSize,
        lineHeight: Math.round(settings.fontSize * settings.lineHeight),
        automaticLayout: true,
        minimap: { enabled: false },
        scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10 },
        contextmenu: false, // 同主编辑器：右键走自定义菜单
        wordWrap: effectiveWrap(),
        columnSelection: settings.editor.columnMode,
        bracketPairColorization: { enabled: settings.editor.rainbowBrackets },
        readOnly: docs.activeTab?.large === true,
      })
      secondaryEditor.addCommand(m.KeyMod.CtrlCmd | m.KeyCode.KeyF, () => ui.openFindPanel())
      secondaryEditor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
    } else {
      secondaryEditor?.dispose()
      secondaryEditor = null
    }
  },
  { immediate: false },
)

// P3 深浅主题实时切换（视图菜单「深色模式」/ settingsLoaded）：Monaco vs / vs-dark
watch(
  () => settings.editor.theme,
  (theme) => {
    monacoApi?.editor.setTheme(theme === 'dark' ? 'vs-dark' : 'vs')
  },
)

/* ---- P3 截图粘贴成文件：Markdown 标签内拦截 image/* 剪贴板项 → 宿主落盘 md 目录
 * assets/ → imagePasted 回包后光标处插入 ![截图](相对路径)（预览自动闭环 readImage）。
 * 剪贴板无图片则放行默认文本粘贴；非 Markdown 标签不接管。 ---- */

/** 在途粘贴请求的目标 model 队列（宿主按序回包，FIFO 对应防粘贴后切标签错位插入） */
const pendingPastes: MonacoTextModel[] = []
let offHostMessages: (() => void) | null = null

function onPaste(ev: ClipboardEvent): void {
  const tab = docs.activeTab
  if (tab === null || tab.large === true || tab.format !== 'Markdown') return // 大文件只读标签不接管
  const items = ev.clipboardData?.items
  if (items === undefined) return
  let blob: Blob | null = null
  for (let i = 0; i < items.length; i++) {
    const it = items[i]
    if (it.kind === 'file' && it.type.startsWith('image/')) {
      blob = it.getAsFile()
      break
    }
  }
  if (blob === null) return // 剪贴板无图片 → 默认文本粘贴照常
  ev.preventDefault()
  const model = tab.model
  const reader = new FileReader()
  reader.onload = () => {
    const result = reader.result
    if (typeof result !== 'string') return
    const comma = result.indexOf(',') // data:image/png;base64,XXXX → 纯 base64
    if (comma < 0) return
    pendingPastes.push(model)
    sendImagePaste(result.slice(comma + 1), tab.path) // null = 未保存标签，宿主回错误提示
  }
  reader.readAsDataURL(blob)
}

/** imagePasted / imagePasteFailed 回包：插入引用 / alert 提示（标签已关闭则丢弃） */
function onHostMsg(msg: HostMessage): void {
  if (msg.t === 'imagePasteFailed') {
    pendingPastes.shift()
    void alertBox(tf('doc.pasteFail', msg.error), { kind: 'error' })
    return
  }
  if (msg.t !== 'imagePasted') return
  const model = pendingPastes.shift()
  if (model === undefined || !docs.tabs.some((t) => t.model === model)) return
  const text = `\n![截图](${msg.path})\n`
  const pos = editor !== null && editor.getModel() === model ? editor.getPosition() : null
  if (pos !== null) {
    editor?.executeEdits('image-paste', [
      {
        range: { startLineNumber: pos.lineNumber, startColumn: pos.column, endLineNumber: pos.lineNumber, endColumn: pos.column },
        text,
      },
    ])
    return
  }
  // 光标不可得（粘贴后切走了标签）：追加到该 model 文末，不丢截图
  const last = model.getLineCount()
  const col = model.getLineContent(last).length + 1
  model.applyEdits([
    { range: { startLineNumber: last, startColumn: col, endLineNumber: last, endColumn: col }, text },
  ])
}

/** 右键（contextmenu: false 后 Monaco 不再吞）：容器级接管 → ContextMenu.vue 自定义菜单
 * （剪切/复制/粘贴/全选 + 格式化 + JSON 压缩/转义/去转义，随界面语言）。
 * 大文件只读标签与空标签不开（无可操作内容）。 */
function onContextMenu(ev: MouseEvent): void {
  if (docs.activeTab === null || docs.activeTab.large === true) return
  ev.preventDefault()
  ui.openContextMenu(ev.clientX, ev.clientY)
}

onBeforeUnmount(() => {
  if (previewScrollTimer !== undefined) window.clearTimeout(previewScrollTimer)
  if (lineCountSub !== null) lineCountSub.dispose()
  lineCountSub = null
  container.value?.removeEventListener('paste', onPaste)
  offHostMessages?.()
  offHostMessages = null
  pendingPastes.length = 0
  monacoApi = null
  docs.setEditor(null)
  secondaryEditor?.dispose()
  secondaryEditor = null
  editor?.dispose()
  editor = null
})
</script>

<template>
  <div class="editor-host-split" @contextmenu="onContextMenu">
    <div ref="container" class="editor-host"></div>
    <div v-if="ui.splitView" ref="secondaryContainer" class="editor-host editor-host-secondary"></div>
  </div>
</template>
