<script setup lang="ts">
/** Monaco 宿主：单编辑器实例 + 激活标签 model 切换 + 光标采集 + ready 上报
 * + 设置实时应用（字体/字号/行间距，P2 Task 5）+ 滚动比例采集（P3 预览同步）
 * + Monaco 主题跟随 settings（P3 深浅主题）+ 截图粘贴成文件（P3：Markdown 标签内
 * 拦截 image/* 剪贴板 → 宿主落盘 assets/ → 光标处插入 ![截图](相对路径)）。
 * P4：同文件双视图分屏（ui.splitView → 副编辑器实例，同一 model 独立滚动/视口，
 * 主编辑器保持 documents.editor 引用职责：格式化写回/查找面板定位）。
 * Ctrl+S 等全局快捷键统一在 App.vue 的 window keydown 处理；本组件仅注册 Ctrl+F
 * 覆盖 Monaco 内置查找（P3 查找接管：内置部件不再弹出，改开多条件查找面板）。 */

import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { onHostMessage, sendImagePaste } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { tf } from '../i18n'
import { alertBox } from '../msgbox'
import { matchesWheelBinding } from '../keys'
import { loadMonaco } from '../monaco'
import { previewKind } from '../preview'
import { basename, useDocuments } from '../stores/documents'
import { cjkFamilyCss, useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'
import MergePane from './MergePane.vue'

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

/** P4 大文件行号映射：窗口 model 行号（1..500）→ 真实文件行号（startLine + ln - 1）；
 * 普通标签返回 model 行号原值（Monaco 默认渲染）。回调在每次行渲染时取当前
 * largeState（响应式 store），换窗后行号自动跟随，无须重设选项。
 * startLine = 0（窗口未落位/瞬态）时回退 ln，避免显示负数/0 行号 */
function renderLineNumber(ln: number): string {
  const tab = docs.activeTab
  if (tab !== null && tab.large === true && tab.largeState !== undefined) {
    const start = tab.largeState.startLine
    if (start > 0) return String(start + ln - 1)
  }
  return String(ln)
}

/* ---- 鼠标悬停十字阴影（settings.editor.crosshair 门控，设置面板开关）：
 * 横向 = 悬停行整行底色；纵向 = 悬停列在可视行上的字符格底色（逐行 inline 装饰，
 * 宽度自然跟随字符/CJK 字形；短行/行尾无该列字符格则跳过）。阴影严格落在鼠标
 * 所在行列（e.target.position 精确命中），不做同值文本匹配——「08 08」悬停
 * 第一个 08 仅其列铺阴影，第二个不受影响。仅位置变化时重建；滚动时按最近悬停
 * 位置补齐新入视口行的纵格。 ---- */

/** 十字阴影装饰集（主/副编辑器各一；切 model、关设置、鼠标移出时清空） */
let crosshairMain: MonacoDecorationsCollection | null = null
let crosshairSec: MonacoDecorationsCollection | null = null

/** 构造十字阴影装饰：悬停行整行 + 可视行内悬停列的字符格 */
function buildCrosshair(ed: MonacoStandaloneCodeEditor, pos: MonacoCursorPosition): MonacoDeltaDecoration[] {
  const model = ed.getModel()
  if (model === null) return []
  const lineCount = model.getLineCount()
  const out: MonacoDeltaDecoration[] = [
    {
      range: { startLineNumber: pos.lineNumber, startColumn: 1, endLineNumber: pos.lineNumber, endColumn: 1 },
      options: { isWholeLine: true, className: 'crosshair-line' },
    },
  ]
  for (const r of ed.getVisibleRanges()) {
    const end = Math.min(r.endLineNumber, lineCount)
    for (let ln = r.startLineNumber; ln <= end; ln++) {
      if (pos.column >= model.getLineMaxColumn(ln)) continue // 行尾/短行无该列字符格：不铺
      out.push({
        range: { startLineNumber: ln, startColumn: pos.column, endLineNumber: ln, endColumn: pos.column + 1 },
        options: { inlineClassName: 'crosshair-col' },
      })
    }
  }
  return out
}

/** 为编辑器实例挂十字阴影（mousemove 定位 + mouseleave 清除 + 滚动补格）；返回装饰集 */
function attachCrosshair(ed: MonacoStandaloneCodeEditor): MonacoDecorationsCollection {
  const decos = ed.createDecorationsCollection()
  /** 最近悬停位置与签名（null = 鼠标不在文本区；签名防同格重复重建装饰） */
  let lastPos: MonacoCursorPosition | null = null
  let lastKey = ''
  ed.onMouseMove((e) => {
    const pos = e.target?.position ?? null
    if (!settings.editor.crosshair || pos === null) {
      if (lastKey !== '') {
        lastKey = ''
        lastPos = null
        decos.clear()
      }
      return
    }
    const key = `${pos.lineNumber}:${pos.column}`
    if (key === lastKey) return
    lastKey = key
    lastPos = pos
    decos.set(buildCrosshair(ed, pos))
  })
  ed.onMouseLeave(() => {
    lastKey = ''
    lastPos = null
    decos.clear()
  })
  // 滚动后新入视口的行需要补纵格（装饰随 model 滚动，可视范围外本就不渲染）
  ed.onDidScrollChange(() => {
    if (lastPos !== null && settings.editor.crosshair) decos.set(buildCrosshair(ed, lastPos))
  })
  return decos
}

const container = ref<HTMLElement | null>(null)

/** 主题三值 → Monaco 主题名（P4 后迭代护眼：green = vs 浅色底座 + 豆沙绿背景覆盖） */
function monacoThemeName(theme: 'light' | 'dark' | 'green'): string {
  if (theme === 'dark') return 'vs-dark'
  if (theme === 'green') return 'crabpad-green'
  return 'vs'
}

/** 护眼主题注册（一次即可；仅覆盖背景/行号等少数色键，其余继承 vs 语法配色） */
function defineGreenTheme(m: MonacoApi): void {
  m.editor.defineTheme('crabpad-green', {
    base: 'vs',
    inherit: true,
    rules: [],
    colors: {
      'editor.background': '#C7EDCC',
      'editor.foreground': '#1D1D1F',
      'editorLineNumber.foreground': '#5F6B61',
      'editorLineNumber.activeForeground': '#1D1D1F',
    },
  })
}
/** 滚轮列选择监听挂载点（编辑区分屏容器；捕获期先于 Monaco 内部 wheel 监听） */
const splitRoot = ref<HTMLElement | null>(null)
let editor: MonacoStandaloneCodeEditor | null = null
let monacoApi: MonacoApi | null = null

onMounted(async () => {
  // 滚轮列选择：捕获期先于 Monaco 内部 wheel 监听（preventDefault + stopPropagation
  // 拦下其滚动），仅修饰键组合命中时接管；mousedown 亦捕获期复位会话
  splitRoot.value?.addEventListener('wheel', onWheelCapture, { capture: true, passive: false })
  splitRoot.value?.addEventListener('mousedown', onWheelSelectReset, true)
  // Ctrl+Shift+Alt+左键拖拽列选择：捕获期入口（命中三修饰键才接管，见 onDragColumnDown）
  splitRoot.value?.addEventListener('mousedown', onDragColumnDown, true)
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
    lineNumbers: renderLineNumber, // P4：大文件窗口显示真实文件行号（映射见上）
    // 关闭内置「奇奇怪怪的框」：词出现处高亮（光标落在 08 上全文件 08 都画框）、
    // 选中文本出现处、括号匹配框——数据文件同值列满屏框的观感来源
    occurrencesHighlight: 'off',
    selectionHighlight: false,
    matchBrackets: 'never',
    renderLineHighlight: 'none', // 当前行边框盒关闭（行定位由十字阴影承担）
    unicodeHighlight: { ambiguousCharacters: false }, // 全角标点：；（）等不再画"易混淆字符"框
  })
  // P3 深浅主题 + 护眼：持久化主题在建实例后立即应用（注册 green 后按三值映射）
  defineGreenTheme(monaco)
  monaco.editor.setTheme(monacoThemeName(settings.editor.theme))
  // P3 查找接管：addCommand 覆盖 Monaco 内置 Ctrl+F（内置查找部件不再弹出）改开
  // 多条件查找面板。已知取舍：addCommand 不感知自定义键位——用户把 find 改绑其他键后
  // Ctrl+F 仍会打开面板（Monaco 仅吞注册过的组合键；改绑键位由 App.vue 捕获期分发）。
  editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyF, () => ui.openFindPanel())
  editor.updateOptions({ readOnly: docs.activeTab?.large === true }) // P3 Task 6 大文件只读
  editor.setModel(docs.activeTab?.model ?? null)
  refreshSingleLine() // 初始标签的单行监听（后续切换由 model watch 驱动）
  editor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
  editor.onDidScrollChange(onEditorScroll) // P3：预览滚动同步 + 大文件滚动驱动换窗
  crosshairMain = attachCrosshair(editor) // 悬停十字阴影（crosshair 设置门控）
  docs.setEditor(editor) // 格式化写回时保持光标位置（documents store 消费）
  container.value.addEventListener('paste', onPaste)
  offHostMessages = onHostMessage(onHostMsg)
  emit('ready')
})

/** P3 滚动监听（双职责）：
 * 1) 编辑器 → 预览同步：仅预览开启时推「行序比值」（可视首行/总行数），RAF 合并
 *    高频滚动事件 + 微差丢弃（PreviewPane 块级锚点映射消费；方向锁在预览侧——
 *    旧「像素比例 + 100ms 定时器」方案在长文档上乒乓拉扯，是滚动卡顿主因之一）
 * 2) 大文件滚动驱动换窗：当前大文件标签时，可视行接近窗口边界 → 自动请求
 *    相邻窗口（ensureVisibleWindow 内部含 pending 互斥与 200 行守卫阈值） */
let previewSyncRaf = 0
let previewSyncPending = 0
let previewSyncSeq = 0
let largeScrollTimer: number | undefined
/** previewKind 结果缓存（键 = path+语言 id；语言嗅探升级自动换新键；上限防涨） */
const previewKindCache = new Map<string, boolean>()

function previewKindCached(tab: ReturnType<typeof useDocuments>['activeTab']): boolean {
  if (tab === null) return false
  const key = `${tab.path ?? ''}
${tab.model.getLanguageId()}`
  let hit = previewKindCache.get(key)
  if (hit === undefined) {
    if (previewKindCache.size > 64) previewKindCache.clear()
    hit = previewKind(tab) !== null
    previewKindCache.set(key, hit)
  }
  return hit
}

function onEditorScroll(_e: { scrollTop: number }): void {
  // 行序比值由 getVisibleRanges 计算（不再用 scrollTop 像素比例），事件载荷无需读取
  const tab = docs.activeTab
  const editor = docs.editor
  if (editor === null) return
  // 大文件：滚动驱动换窗（80ms 节流，读取可视行范围）
  // 行号契约：getVisibleRanges 返回 model 行号（1..windowLines），ensureVisibleWindow
  // 的守卫比较用文件行号——必须先换算（startLine + model行 - 1），否则
  // model 可视行恒小于 startLine+GUARD（如 500 < 29875），“接近窗口顶”分支
  // 恒真 → 每次解锁都向上换窗 → 视口倒序狂奔到第 1 行（跳转定位也被冲走）
  if (tab !== null && tab.large === true && tab.largeState !== undefined) {
    const ls = tab.largeState
    if (ls.windowLines > 0) {
      if (largeScrollTimer !== undefined) return
      largeScrollTimer = window.setTimeout(() => {
        largeScrollTimer = undefined
        const cur = docs.editor
        const curTab = docs.activeTab
        if (cur === null || curTab?.large !== true || curTab.largeState === undefined) return
        const ranges = cur.getVisibleRanges()
        const first = ranges[0]
        if (first === undefined) return
        // model 可视行 → 文件行号（窗口起点平移）
        const offset = curTab.largeState.startLine - 1
        docs.ensureVisibleWindow(
          offset + first.startLineNumber,
          offset + first.endLineNumber,
        )
      }, 80)
    }
    return
  }
  // 预览滚动同步（有插件预览器即推；SVG 单图无溢出侧守卫天然跳过）。
  // 推「可视首行/总行数」行序比值（非像素比例）：预览侧块级锚点按块序插值，
  // 两端内容高度分布不同也能贴合。RAF 合并高频滚动事件，一帧最多一次写 store。
  if (!ui.previewVisible || !previewKindCached(tab)) return
  const model = editor.getModel()
  const total = model !== null ? model.getLineCount() : 0
  if (total <= 0) return
  const ranges = editor.getVisibleRanges()
  const firstLine = ranges[0]?.startLineNumber ?? 1
  const lineRatio = total > 1 ? (firstLine - 1) / (total - 1) : 0
  if (Math.abs(lineRatio - previewSyncPending) < 0.002 && previewSyncRaf !== 0) return
  previewSyncPending = lineRatio
  if (previewSyncRaf !== 0) return
  previewSyncRaf = requestAnimationFrame(() => {
    previewSyncRaf = 0
    if (Math.abs(previewSyncPending - (ui.previewEditorSync?.lineRatio ?? -1)) < 0.002) return
    ui.previewEditorSync = { seq: ++previewSyncSeq, lineRatio: previewSyncPending }
  })
}

// sync：closeTab 摘除标签后立即切走 model，再 dispose 旧 model；
// 换 model 同步重挂单行监听（P4 单行 JSON 不折行的内容事件源）+ 滚轮列选择会话复位
watch(
  () => docs.activeTab?.model ?? null,
  (m) => {
    editor?.setModel(m)
    secondaryEditor?.setModel(m)
    refreshSingleLine()
    wheelCol = null
    crosshairMain?.clear() // 装饰随旧 model 留存，切标签回切会复活旧阴影——切 model 即清
    crosshairSec?.clear()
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
    diffEditor?.updateOptions(opts)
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
    diffEditor?.updateOptions({ wordWrap: effectiveWrap() })
  },
)

// 彩虹括号实时开关（双实例同步；仅对有括号文法的语言生效）
watch(
  () => settings.editor.rainbowBrackets,
  (on) => {
    const opts = { bracketPairColorization: { enabled: on } }
    editor?.updateOptions(opts)
    secondaryEditor?.updateOptions(opts)
    diffEditor?.updateOptions(opts)
  },
)

/* ---- P4 同文件双视图分屏：ui.splitView → 副编辑器实例（同一 model，独立视口/滚动；
 * Ctrl+F 接管与主一致；光标上报双实例并接（焦点侧最后触发）；
 * 主编辑器保持 documents.editor 职责不变 ---- */

const secondaryContainer = ref<HTMLElement | null>(null)
let secondaryEditor: MonacoStandaloneCodeEditor | null = null

/* ---- P4 文件对比：activeTab.diffTarget 有值 → DiffEditor 接管编辑区
 * （左 original = 对比目标只读，右 modified = 当前标签 model 可编辑，差异行级/字符级
 * 高亮 + 中间 sash 原生拖动）；标签级状态，切标签各自独立；退出 = 清 diffTarget。 ---- */

const diffContainer = ref<HTMLElement | null>(null)
let diffEditor: MonacoDiffEditor | null = null

/** 对比态标签（diffTarget 存在的 activeTab；模板窄化用，避免链式可选的 TS 报错） */
const diffTab = computed(() => {
  const tab = docs.activeTab
  return tab !== null && tab.diffTarget !== undefined ? tab : null
})
/** 合并态标签（merge 存在的 activeTab；MergePane 挂载条件 + props 窄化用） */
const mergeTab = computed(() => {
  const tab = docs.activeTab
  return tab !== null && tab.diffTarget !== undefined && tab.merge !== undefined ? tab : null
})

/** 对比模式共享选项（对齐主/副编辑器观感：字体栈/换行/无 minimap/无内置右键等） */
function diffOptions(): MonacoDiffEditorOptions {
  return {
    originalEditable: false, // 左侧对比目标只读
    renderSideBySide: true,
    fontFamily: fontCss(settings.fontFamily),
    fontSize: settings.fontSize,
    lineHeight: Math.round(settings.fontSize * settings.lineHeight),
    automaticLayout: true, // sash 拖动 / 容器尺寸变化自动重排
    minimap: { enabled: false },
    scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10 },
    contextmenu: false, // 右键走自定义菜单（作用于 modified 侧）
    wordWrap: effectiveWrap(),
    bracketPairColorization: { enabled: settings.editor.rainbowBrackets },
    occurrencesHighlight: 'off',
    selectionHighlight: false,
    matchBrackets: 'never',
    renderLineHighlight: 'none',
    unicodeHighlight: { ambiguousCharacters: false },
  }
}

/** 对比视图装配（diffTarget 与 merge 双 watch 共同驱动）：
 * diffTarget 存在且非 merge → 确保 DiffEditor 就绪并挂模型对；merge 中或无对比 → 收起 */
function ensureDiffView(): void {
  const tab = docs.activeTab
  const target = tab?.diffTarget ?? null
  if (target !== null && tab?.merge === undefined) {
    // 互斥：进入对比自动关同文件分屏（两个双栏视图无叠加意义）
    if (ui.splitView) ui.splitView = false
    const m = monacoApi
    if (m === null || diffContainer.value === null) return
    if (diffEditor === null) {
      diffEditor = m.editor.createDiffEditor(diffContainer.value, diffOptions())
      // 光标上报与 Ctrl+F 接管挂 modified（右）侧——对比模式唯一可编辑侧
      const mod = diffEditor.getModifiedEditor()
      mod.addCommand(m.KeyMod.CtrlCmd | m.KeyCode.KeyF, () => ui.openFindPanel())
      mod.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
    }
    diffEditor.setModel({ original: target.model, modified: docs.activeTab?.model ?? target.model })
  } else {
    diffEditor?.dispose()
    diffEditor = null
  }
}

watch(
  () => docs.activeTab?.diffTarget ?? null,
  () => ensureDiffView(),
  // flush:'post'——v-if 容器渲染挂载后触发，ref 已就绪（sync + nextTick 不可靠：
  // sync watcher 先于 render 入队执行时无 pending flush，nextTick 立即 resolve 拿到 null 容器）。
  // dispose 安全：disposeTab 同步段与本 post 回调间无 Monaco 宏任务回调介入窗口。
  { flush: 'post' },
)

// merge 进出：merge 激活 → 收起两栏 DiffEditor（MergePane 接管）；退出 merge → 重建两栏视图
watch(
  () => docs.activeTab?.merge !== undefined,
  () => ensureDiffView(),
  { flush: 'post' },
)

/** 两栏对比的差异导航（工具条 ↑↓）：按 modified（右/当前文件）行序循环定位 */
let diffNavIndex = -1
function navDiffChange(dir: 1 | -1): void {
  if (diffEditor === null) return
  const changes = diffEditor.getLineChanges()
  if (changes === null || changes.length === 0) return
  diffNavIndex = (diffNavIndex + dir + changes.length) % changes.length
  const ln = Math.max(1, changes[diffNavIndex].modifiedStartLineNumber)
  const mod = diffEditor.getModifiedEditor()
  mod.revealLineInCenter(ln)
  mod.setPosition({ lineNumber: ln, column: 1 })
}

// 切标签时对比对变化：modified 始终指向当前标签 model（diffTarget 无变化仅 model 换时）
watch(
  () => docs.activeTab?.model ?? null,
  (m) => {
    const target = docs.activeTab?.diffTarget
    if (diffEditor !== null && target !== undefined && m !== null) {
      diffEditor.setModel({ original: target.model, modified: m })
    }
  },
  { flush: 'sync' },
)

/** P4 同文件分屏拖柄：pointer 拖动改 splitRatio（0.2-0.8 钳制），flexGrow 比例分配 */
function onSashDown(ev: PointerEvent): void {
  const root = splitRoot.value
  if (root === null) return
  ev.preventDefault()
  const el = ev.currentTarget as HTMLElement
  el.setPointerCapture(ev.pointerId)
  const rect = root.getBoundingClientRect()
  const onMove = (e: PointerEvent): void => {
    const ratio = (e.clientX - rect.left) / rect.width
    ui.splitRatio = Math.min(0.8, Math.max(0.2, ratio))
  }
  const onUp = (): void => {
    el.removeEventListener('pointermove', onMove)
    el.removeEventListener('pointerup', onUp)
  }
  el.addEventListener('pointermove', onMove)
  el.addEventListener('pointerup', onUp)
}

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
        lineNumbers: renderLineNumber, // P4：大文件行号映射（同主编辑器）
        readOnly: docs.activeTab?.large === true,
        occurrencesHighlight: 'off', // 同主编辑器：关词出现处/选中出现处/括号匹配框
        selectionHighlight: false,
        matchBrackets: 'never',
        renderLineHighlight: 'none', // 当前行边框盒关闭
        unicodeHighlight: { ambiguousCharacters: false }, // 全角标点不画框
      })
      secondaryEditor.addCommand(m.KeyMod.CtrlCmd | m.KeyCode.KeyF, () => ui.openFindPanel())
      secondaryEditor.onDidChangeCursorPosition((e) => ui.setCursor(e.position.lineNumber, e.position.column))
      crosshairSec = attachCrosshair(secondaryEditor) // 副编辑器同步挂十字阴影
    } else {
      secondaryEditor?.dispose()
      secondaryEditor = null
      crosshairSec = null
    }
  },
  { immediate: false },
)

/* ---- P4 修饰键+滚轮纵向列选择（键位表 columnSelect，默认 Alt+滚轮）：
 * 按住修饰键滚动 = 以当前光标/选区为锚逐行纵向块选（多光标选区，列跨度取锚选区
 * 列区间，短行按行尾钳位）；反向滚动回收，越过锚点即翻转方向。裸滚轮 / 修饰不符
 * 放行原生滚动并结束会话；mousedown、切 model、选区被用户改动（签名比对）均重锚。
 * 大文件只读标签不接管（保留滚动驱动换窗）。 ---- */

/** 滚轮列选择会话（同 model 内连续滚动共享锚点与行距累积） */
interface WheelColumnSession {
  model: MonacoTextModel
  anchorLine: number
  startCol: number
  endCol: number
  /** 有符号行数：正 = 锚点向下扩展，负 = 向上 */
  extent: number
  /** 滚轮 deltaY 累积（像素；每 WHEEL_LINE_PX 折算 1 行，触控板微滚动平滑累积） */
  acc: number
  /** 本会话最后应用的选区签名（下次滚动比对，检测用户点击/输入等选区改动） */
  sig: string
}

let wheelCol: WheelColumnSession | null = null
/** 每行选择的滚轮像素当量（对齐 Monaco 默认滚速观感） */
const WHEEL_LINE_PX = 40

/** 选区签名（行:列-行:列 串接；与 setSelections 构造集一致比对） */
function selectionSig(sels: MonacoSelection[]): string {
  return sels.map((s) => `${s.startLineNumber}:${s.startColumn}-${s.endLineNumber}:${s.endColumn}`).join('|')
}

/** 会话复位：裸滚轮 / mousedown / 切 model 时调用 */
function onWheelSelectReset(): void {
  wheelCol = null
}

function onWheelCapture(ev: WheelEvent): void {
  const binding = settings.keyFor('columnSelect')
  if (binding === '' || !matchesWheelBinding(binding, ev)) {
    wheelCol = null // 裸滚轮 / 修饰不符：结束会话并放行原生滚动
    return
  }
  if (docs.activeTab?.diffTarget !== undefined) return // 对比模式双 model：不接管列选择
  const target = ev.target
  const ed = target instanceof Node && secondaryEditor !== null
    && secondaryContainer.value !== null && secondaryContainer.value.contains(target)
    ? secondaryEditor
    : editor
  const tab = docs.activeTab
  if (ed === null || tab === null || tab.large === true || tab.model !== ed.getModel()) return
  if (ev.deltaY === 0) return // 纯横向滚动（斜轮）：不接管
  ev.preventDefault()
  ev.stopPropagation() // 拦下 Monaco 自身滚动（含 Alt 快滚）
  const model = tab.model
  const lineCount = model.getLineCount()
  // 重锚：无会话 / 换 model / 选区已被用户改动（点击、输入、方向键移动）
  if (wheelCol === null || wheelCol.model !== model || selectionSig(ed.getSelections()) !== wheelCol.sig) {
    const sel = ed.getSelection()
    if (sel === null) return
    const anchorLine = sel.startLineNumber
    // 单行选区保留列跨度；多行流式选区锚行取到行尾（矩形近似）
    const endCol = sel.endLineNumber === sel.startLineNumber
      ? Math.max(sel.startColumn, sel.endColumn)
      : model.getLineMaxColumn(anchorLine)
    wheelCol = {
      model,
      anchorLine,
      startCol: sel.startColumn,
      endCol,
      extent: sel.endLineNumber - sel.startLineNumber,
      acc: 0,
      sig: '',
    }
  }
  const s = wheelCol
  s.acc += ev.deltaMode === 1 ? ev.deltaY * WHEEL_LINE_PX : ev.deltaY
  const lines = Math.trunc(s.acc / WHEEL_LINE_PX)
  s.acc -= lines * WHEEL_LINE_PX
  if (lines === 0) return // 不足一行：累积（触控板）
  s.extent = Math.max(1 - s.anchorLine, Math.min(lineCount - s.anchorLine, s.extent + lines))
  const top = Math.min(s.anchorLine, s.anchorLine + s.extent)
  const bottom = Math.max(s.anchorLine, s.anchorLine + s.extent)
  const sels: MonacoISelection[] = []
  for (let ln = top; ln <= bottom; ln++) {
    const maxCol = model.getLineMaxColumn(ln)
    const c1 = Math.min(s.startCol, maxCol)
    const c2 = Math.min(s.endCol, maxCol)
    sels.push({
      selectionStartLineNumber: ln, selectionStartColumn: c1,
      positionLineNumber: ln, positionColumn: c2,
      startLineNumber: ln, startColumn: c1,
      endLineNumber: ln, endColumn: c2,
    })
  }
  ed.setSelections(sels)
  ed.revealLineInCenterIfOutsideViewport(lines > 0 ? bottom : top)
  s.sig = selectionSig(ed.getSelections())
}

/* ---- Ctrl+Shift+Alt+左键拖拽列选择：三修饰键按住时按下左键锚定，拖动逐行矩形块选
 * （多光标选区，列区间取锚/当前列 min-max，短行按行尾钳位——与滚轮列选择同语义）；
 * 捕获期拦下 Monaco 原生拖选，松开左键或修饰键中途释放、切 model 均结束会话。 ---- */

/** 拖拽列选择会话（左键按下到抬起） */
interface DragColumnSession {
  ed: MonacoStandaloneCodeEditor
  model: MonacoTextModel
  anchorLine: number
  anchorCol: number
}

let dragCol: DragColumnSession | null = null

/** 会话结束：摘除 window 级移动/抬起监听（会话期内才挂载，避免常驻开销） */
function endDragColumn(): void {
  if (dragCol === null) return
  dragCol = null
  window.removeEventListener('mousemove', onDragColumnMove, true)
  window.removeEventListener('mouseup', onDragColumnUp, true)
}

function onDragColumnMove(ev: MouseEvent): void {
  const s = dragCol
  if (s === null) return
  if ((ev.buttons & 1) === 0 || !(ev.ctrlKey || ev.metaKey) || !ev.altKey || !ev.shiftKey) {
    endDragColumn() // 左键/任一修饰键中途松开：结束
    return
  }
  if (s.ed.getModel() !== s.model) {
    endDragColumn() // 拖拽中切标签/换 model：结束
    return
  }
  ev.preventDefault()
  const pos = s.ed.getTargetAtClientPoint(ev.clientX, ev.clientY)?.position ?? null
  if (pos === null) return // 行号栏/视口外：保持上次选区
  const top = Math.min(s.anchorLine, pos.lineNumber)
  const bottom = Math.max(s.anchorLine, pos.lineNumber)
  const c1 = Math.min(s.anchorCol, pos.column)
  const c2 = Math.max(s.anchorCol, pos.column)
  const sels: MonacoISelection[] = []
  for (let ln = top; ln <= bottom; ln++) {
    const maxCol = s.model.getLineMaxColumn(ln)
    const a = Math.min(c1, maxCol)
    const b = Math.min(c2, maxCol)
    sels.push({
      selectionStartLineNumber: ln, selectionStartColumn: a,
      positionLineNumber: ln, positionColumn: b,
      startLineNumber: ln, startColumn: a,
      endLineNumber: ln, endColumn: b,
    })
  }
  s.ed.setSelections(sels)
  s.ed.revealLineInCenterIfOutsideViewport(pos.lineNumber)
}

function onDragColumnUp(): void {
  endDragColumn()
}

/** mousedown 捕获（拖拽列选择入口）：Ctrl+Shift+Alt+左键且命中文本区才接管 */
function onDragColumnDown(ev: MouseEvent): void {
  if (ev.button !== 0 || !(ev.ctrlKey || ev.metaKey) || !ev.altKey || !ev.shiftKey) return
  if (docs.activeTab?.diffTarget !== undefined) return // 对比模式双 model：不接管列选择
  const target = ev.target
  const ed = target instanceof Node && secondaryEditor !== null
    && secondaryContainer.value !== null && secondaryContainer.value.contains(target)
    ? secondaryEditor
    : editor
  const tab = docs.activeTab
  if (ed === null || tab === null || tab.model !== ed.getModel()) return
  const pos = ed.getTargetAtClientPoint(ev.clientX, ev.clientY)?.position ?? null
  if (pos === null) return // 行号栏/空白区：放行原生行为
  ev.preventDefault()
  ev.stopImmediatePropagation() // 拦下 Monaco 原生拖选（同元素后置监听仅滚轮会话复位，无副作用）
  wheelCol = null
  dragCol = { ed, model: tab.model, anchorLine: pos.lineNumber, anchorCol: pos.column }
  ed.setSelections([{ // 锚点落为单光标（选区签名与滚轮列选择会话口径一致）
    selectionStartLineNumber: pos.lineNumber, selectionStartColumn: pos.column,
    positionLineNumber: pos.lineNumber, positionColumn: pos.column,
    startLineNumber: pos.lineNumber, startColumn: pos.column,
    endLineNumber: pos.lineNumber, endColumn: pos.column,
  }])
  window.addEventListener('mousemove', onDragColumnMove, true)
  window.addEventListener('mouseup', onDragColumnUp, true)
}

// 十字阴影开关（设置面板实时生效）：关闭即清空双实例装饰；开启无须动作——下次 mousemove 自然重建
watch(
  () => settings.editor.crosshair,
  (on) => {
    if (!on) {
      crosshairMain?.clear()
      crosshairSec?.clear()
    }
  },
)

// P3 深浅主题 + 护眼实时切换（视图菜单「主题」/ 设置面板 / settingsLoaded）：Monaco 三值映射
watch(
  () => settings.editor.theme,
  (theme) => {
    monacoApi?.editor.setTheme(monacoThemeName(theme))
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
  splitRoot.value?.removeEventListener('wheel', onWheelCapture, { capture: true })
  splitRoot.value?.removeEventListener('mousedown', onWheelSelectReset, true)
  splitRoot.value?.removeEventListener('mousedown', onDragColumnDown, true)
  endDragColumn() // 会话在途则摘除 window 级监听
  wheelCol = null
  if (previewSyncRaf !== 0) cancelAnimationFrame(previewSyncRaf)
  if (lineCountSub !== null) lineCountSub.dispose()
  lineCountSub = null
  container.value?.removeEventListener('paste', onPaste)
  offHostMessages?.()
  offHostMessages = null
  pendingPastes.length = 0
  crosshairMain = null // 装饰集随 editor.dispose 释放，引用置空防悬垂
  crosshairSec = null
  monacoApi = null
  docs.setEditor(null)
  diffEditor?.dispose()
  diffEditor = null
  secondaryEditor?.dispose()
  secondaryEditor = null
  editor?.dispose()
  editor = null
})
</script>

<template>
  <div ref="splitRoot" class="editor-host-split" @contextmenu="onContextMenu">
    <!-- 普通编辑（含同文件双视图）：对比模式隐藏但不销毁主编辑器实例
         （v-show 保活——编辑器挂在此容器上，销毁重建成本高） -->
    <div
      v-show="docs.activeTab?.diffTarget === undefined"
      ref="container"
      class="editor-host"
      :style="ui.splitView ? { flex: `${ui.splitRatio} 1 0` } : undefined"
    ></div>
    <!-- P4 同文件分屏拖柄：拖动调主/副栏宽（比例存 ui.splitRatio，会话内） -->
    <div
      v-if="ui.splitView && docs.activeTab?.diffTarget === undefined"
      class="split-sash"
      @pointerdown="onSashDown"
    ></div>
    <div
      v-if="ui.splitView"
      v-show="docs.activeTab?.diffTarget === undefined"
      ref="secondaryContainer"
      class="editor-host editor-host-secondary"
      :style="{ flex: `${1 - ui.splitRatio} 1 0` }"
    ></div>
    <!-- P4 文件对比：DiffEditor（原生差异高亮 + 中间 sash 拖宽）+ 顶部工具条
         （差异导航/进入合并/退出比较）；merge 激活时整区切换为 MergePane 三栏 -->
    <div
      v-if="diffTab !== null && diffTab.merge === undefined"
      class="diff-wrap"
    >
      <div class="diff-toolbar">
        <span class="diff-toolbar-label" :title="diffTab.diffTarget?.path">
          {{ basename(diffTab.diffTarget?.path ?? null) }}
        </span>
        <span class="merge-spacer"></span>
        <button class="merge-btn" :title="tf('diff.prev')" @click="navDiffChange(-1)">↑</button>
        <button class="merge-btn" :title="tf('diff.next')" @click="navDiffChange(1)">↓</button>
        <button class="merge-btn" @click="docs.enterMerge()">{{ tf('diff.enterMerge') }}</button>
        <button class="merge-btn" @click="docs.stopDiff()">{{ tf('menu.diffExit') }}</button>
        <span class="merge-spacer"></span>
        <span class="diff-toolbar-label" :title="diffTab.path ?? undefined">
          {{ basename(diffTab.path) }}
        </span>
      </div>
      <div ref="diffContainer" class="editor-host editor-host-diff"></div>
    </div>
    <!-- P4 迭代 2：三栏合并（IDEA 式；apply = 中间结果写回当前标签 model） -->
    <MergePane
      v-if="mergeTab !== null"
      :left-model="mergeTab.model"
      :right-model="mergeTab.diffTarget!.model"
      :merge-model="mergeTab.merge!.model"
      @apply="docs.exitMerge(true)"
      @exit="docs.exitMerge(false)"
    />
  </div>
</template>
