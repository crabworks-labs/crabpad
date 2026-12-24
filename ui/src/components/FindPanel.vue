<script setup lang="ts">
/** 多条件查找面板（P2 Task 6）：汉字规则组合（包含/不包含/开头是/结尾是/整词匹配 ×
 * 并且/或者/排除），SQL 多条件拼接式逐行编辑；引擎为纯函数 find/engine.ts（行级匹配、零正则）。
 * P4 IDEA 风格改造：编辑区右上浮层（editor-stack 内绝对定位）；首行为主查找行
 * （放大镜 + 内嵌命中计数 + 「Aa」大小写切换 + ↑↓/高亮笔/关闭图标钮），
 * 附加条件行对齐排列；大小写为行内 Aa 图标切换（IDEA 交互），不再是下拉。
 * 非模态：条件变更 300ms 防抖重算；Enter 下一个 / Shift+Enter 上一个 / Esc 关闭；
 * 全部高亮 = 命中行整行装饰（App.vue 全局 `<style>` .find-line-hit）；Ctrl+F 由 App.vue 捕获期拦截切换。
 * P3 查找历史：命中导航即记录条件组快照（describe() 摘要去重置顶，≤8 条，
 * localStorage 持久化，应用级共享）；「历史」折叠行点击 chip 回填条件。
 * P4 后台化：大文件查找改宿主后台线程（searchFile 带 seq，宿主活动序号失效旧查询），
 * 增量批次先到先跳（首命中单条急送 + 满批回送，首批自动定位首个命中——
 * 250ms 防抖：输入期间中间查询不连环跳，停手即直跳）；
 * searchProgress 驱动扫描中状态；条件清空/切普通标签/关闭面板发 searchCancel 停扫。
 * P4 默认高亮：全部高亮默认开启——命中行内全部出现处以关键字底色标出
 * （find-word-hit 词级，IDEA 默认行为；高亮笔可关），搜索即看见关键字在哪。
 * P4 跳转精度：大文件命中窗口内免换窗直落（行内精确选中），窗口外开窗落位后
 * 经 pendingLargeReveal 补选；换窗高亮即时重映射，当前行以 find-line-current 标记。
 * 编辑器实例复用 documents store 的 docs.editor（EditorHost 注册），不经新访问器。
 * 组件形态（naive 批次二）：「＋ 添加条件」= `AppButton size="tiny" dashed`（原族是
 * 虚线幽灵钮，naive 有 `n-button--dashed` 等档；`align-self: flex-start` 由原规则内联
 * 到元素上保住列布局里的左对齐）。留 chrome 的族：`find-inbtn`「Aa」/`find-icon-btn`
 * ↑↓·高亮笔·导出·关闭（纯 SVG 字形）、`find-history-toggle`（无边框透明文字钮 = naive
 * `text` 变体，随包 tbl 里 `n-button--text` 规则数为 0）、`find-chip`（历史摘要胶囊）、
 * `find-progress-stop`（进度行方形停止字形）。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendSearchCancel, sendSearchFile, sendSearchFileExtract } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import {
  CONNECTOR_OPTIONS,
  RULE_OPTIONS,
  firstHit,
  hasEmptyCondition,
  lineHits,
  matchLines,
  type Connector,
  type FindCondition,
  type Rule,
} from '../find/engine'
import { t, tf } from '../i18n'
import { alertBox } from '../msgbox'
import { useDocuments } from '../stores/documents'
import { AppButton, AppSelect } from 'crabpad-ui'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

/** 本地化人读摘要（引擎 describe 的 i18n 版，见 engine.ts 中文原版） */
function describeLocalized(conds: FindCondition[]): string {
  return conds
    .map((c, i) => {
      const conn = i === 0 || c.connector === null ? '' : `${t(`conn.${c.connector ?? 'and'}`)} `
      const cs = c.caseSensitive ? `（${t('find.caseSensitive')}）` : ''
      return `${conn}${t(`rule.${c.rule}`)}“${c.text}”${cs}`
    })
    .join(' ')
}

/* ---- 条件草稿（模块级：面板关闭再打开不丢失，本次会话内保留） ---- */

let nextCondId = 1

function newCondition(connector: Connector | null): FindCondition {
  return { id: nextCondId++, connector, rule: 'contains', text: '', caseSensitive: false }
}

const conditions = reactive<FindCondition[]>([newCondition(null)])

function addCondition(): void {
  conditions.push(newCondition(conditions.length === 0 ? null : 'and'))
}

/** 移除条件；删空自动补一条空条件，并维护首条件无连接词不变式 */
function removeCondition(i: number): void {
  conditions.splice(i, 1)
  if (conditions.length === 0) conditions.push(newCondition(null))
  conditions[0].connector = null
}

/* ---- P3 查找历史：条件组快照 localStorage 持久化 + 「历史」折叠行回填 ---- */

const HISTORY_KEY = 'crabpad-find-history'
const HISTORY_MAX = 8

/** 历史条目（可序列化条件快照：不含运行时 id，回填时重新发号） */
interface HistoryEntry {
  summary: string
  conditions: { connector: Connector | null; rule: Rule; text: string; caseSensitive: boolean }[]
}

const history = ref<HistoryEntry[]>([])
const historyOpen = ref(false)

const RULE_SET = new Set(RULE_OPTIONS.map((o) => o.value))
const CONNECTOR_SET = new Set(CONNECTOR_OPTIONS.map((o) => o.value))

/** 启动装载：逐条形状校验，损坏数据整体静默丢弃（历史仅是便利功能，不阻断查找） */
function loadHistory(): void {
  let raw: string | null
  try {
    raw = window.localStorage.getItem(HISTORY_KEY)
  } catch {
    return // 存储被禁（隐私模式等）：静默降级为无历史
  }
  if (raw === null) return
  let v: unknown
  try {
    v = JSON.parse(raw)
  } catch {
    return
  }
  if (!Array.isArray(v)) return
  const out: HistoryEntry[] = []
  for (const item of v.slice(0, HISTORY_MAX)) {
    if (typeof item !== 'object' || item === null) continue
    const o = item as Record<string, unknown>
    if (typeof o.summary !== 'string' || !Array.isArray(o.conditions)) continue
    const conds: HistoryEntry['conditions'] = []
    let ok = true
    for (const c of o.conditions) {
      if (typeof c !== 'object' || c === null) {
        ok = false
        break
      }
      const cc = c as Record<string, unknown>
      if (
        typeof cc.rule !== 'string' || !RULE_SET.has(cc.rule as Rule)
        || !(cc.connector === null || (typeof cc.connector === 'string' && CONNECTOR_SET.has(cc.connector as Connector)))
        || typeof cc.text !== 'string' || typeof cc.caseSensitive !== 'boolean'
      ) {
        ok = false
        break
      }
      conds.push({
        connector: cc.connector as Connector | null,
        rule: cc.rule as Rule,
        text: cc.text,
        caseSensitive: cc.caseSensitive,
      })
    }
    if (ok && conds.length > 0) out.push({ summary: o.summary, conditions: conds })
  }
  history.value = out
}

function persistHistory(): void {
  try {
    window.localStorage.setItem(HISTORY_KEY, JSON.stringify(history.value))
  } catch {
    /* 写入失败静默（配额满等） */
  }
}

/** 执行查找（命中导航）时记录：describe 摘要去重置顶，最多 8 条 */
function pushHistory(): void {
  if (hasEmptyCondition(conditions)) return
  const summary = describeLocalized(conditions)
  const snapshot = conditions.map((c) => ({
    connector: c.connector,
    rule: c.rule,
    text: c.text,
    caseSensitive: c.caseSensitive,
  }))
  history.value = [{ summary, conditions: snapshot }, ...history.value.filter((h) => h.summary !== summary)]
    .slice(0, HISTORY_MAX)
  persistHistory()
}

/** 历史回填：整体替换当前条件（重新发号；维护首条件无连接词不变式；watch 触发重算） */
function applyHistory(h: HistoryEntry): void {
  conditions.splice(0, conditions.length, ...h.conditions.map((c) => ({ ...c, id: nextCondId++ })))
  conditions[0].connector = null
}

/* ---- 下拉取值（naive NSelect：value 单向下发 + @update:value 回写，取值即选项值） ---- */

/** 附加条件行的连接词/规则选项（naive options 形态；label 走 i18n，随语言切换重算） */
const connectorOptions = computed(() =>
  CONNECTOR_OPTIONS.map((o) => ({ value: o.value, label: t(`conn.${o.value}`) })),
)
const ruleOptions = computed(() =>
  RULE_OPTIONS.map((o) => ({ value: o.value, label: t(`rule.${o.value}`) })),
)

function onConnectorChange(c: FindCondition, value: string): void {
  c.connector = value as Connector
}

function onRuleChange(c: FindCondition, value: string): void {
  c.rule = value as Rule
}

/** 大小写切换（IDEA 风格「Aa」内嵌图标按钮，替代下拉） */
function toggleCase(c: FindCondition): void {
  c.caseSensitive = !c.caseSensitive
}

/* ---- 匹配计算：条件变更防抖重算；切标签/内容变更即时或防抖重算。
 * P4 后台化：大文件查找改宿主后台线程（UI 不冻结）——searchFile 带 seq，
 * 宿主活动序号失效旧查询；回包 searchProgress（进度）+ searchResult（增量批次
 * + 终包）。普通文件维持内存引擎。 ---- */

const matchedLines = ref<number[]>([])
/** 当前命中序号（-1 = 尚未跳转，仅显示总数） */
const matchIndex = ref(-1)
/** 流式查找被 10000 上限截断（searchResult 终包写入） */
const searchTruncated = ref(false)
/** 宿主后台扫描中（大文件）：true 期间进度行显示，批次到达即可先跳转 */
const searching = ref(false)
/** searchProgress 累计已扫行数 / 已知命中数（扫描中展示） */
const scannedLines = ref(0)
const progressHits = ref(0)
/** 已扫字节 / 文件总字节（宿主 2026-09-21 进度条重做新增；旧宿主回包缺字段 = 0 → 不定态滑条兜底） */
const scannedBytes = ref(0)
const totalBytes = ref(0)
/** 本组件发出的查询序号（宿主侧失效判定；回包 seq 不等即丢弃）；每查询 +1 */
let searchSeq = 0
/** 首批自动定位已触发（一次查询仅首跳；用户先导航则不抢跳） */
let autoJumped = false
/** 待决首跳（autoJump 防抖 250ms）：首批次到达不立即跳——条件输入期间 300ms 防抖
 * 会逐字触发新查询，中间查询的首命中跳转将连环换窗（表现为页面反复滚动）；
 * 稳定 250ms 无新查询才跳，停手即直接定位首个命中 */
let autoJumpTimer: number | undefined
/** 全部高亮（命中词级 + 行级底色）：P4 默认开启——搜索即应看见关键字在哪 */
const highlightAll = ref(true)
const rootEl = ref<HTMLElement | null>(null)

/** 取消在途宿主扫描（「不再有新查询」场景：条件清空/切普通标签/卸载面板/进度行停止钮）；
 * 新查询场景不必显式取消——新 seq 落宿主即失效旧扫描线程 */
function cancelPendingSearch(): void {
  if (!searching.value) return
  searching.value = false
  scannedLines.value = 0
  progressHits.value = 0
  scannedBytes.value = 0
  totalBytes.value = 0
  sendSearchCancel()
}

/** 取消待决首跳（新查询到来/面板卸载时；旧查询的目标行已无意义） */
function cancelAutoJump(): void {
  if (autoJumpTimer !== undefined) {
    window.clearTimeout(autoJumpTimer)
    autoJumpTimer = undefined
  }
}

/** 首批命中自动定位（防抖）：250ms 内无新查询才跳——输入期间中间查询不连环跳；
 * 终包（done=true）到达即条件稳定，立即触发不再等待 */
function scheduleAutoJump(line0: number, immediate = false): void {
  cancelAutoJump()
  const fire = (): void => {
    autoJumpTimer = undefined
    if (autoJumped) {
      diagLog('autojump', 'skip: already jumped')
      return
    }
    if (matchIndex.value >= 0) {
      diagLog('autojump', 'skip: user navigated')
      return
    }
    diagLog('autojump', `fire -> line0=${line0}`)
    autoJumped = true
    matchIndex.value = 0
    pushHistory()
    gotoMatch(line0)
  }
  if (immediate) {
    fire()
    return
  }
  autoJumpTimer = window.setTimeout(fire, 250)
}

let recomputeTimer: number | undefined
/** 大文件最近一次查询签名（path + 条件组）：窗口重载等重复触发时复用结果不重发 */
let lastLargeQuery = ''
let offHostMessages: (() => void) | null = null

function scheduleRecompute(): void {
  if (recomputeTimer !== undefined) window.clearTimeout(recomputeTimer)
  recomputeTimer = window.setTimeout(() => {
    recomputeTimer = undefined
    recompute()
  }, 300)
}

function recompute(): void {
  const tab = docs.activeTab
  if (tab !== null && tab.large === true) {
    if (hasEmptyCondition(conditions)) {
      cancelPendingSearch()
      matchedLines.value = []
      matchIndex.value = -1
      searchTruncated.value = false
      pendingLargeReveal = -1
      lastLargeQuery = ''
      refreshHighlight()
      return
    }
    const query = JSON.stringify({
      p: tab.path,
      c: conditions.map((c) => [c.connector, c.rule, c.text, c.caseSensitive]),
    })
    if (query === lastLargeQuery) {
      refreshHighlight() // 同查询（如窗口重载）：结果仍有效，仅重映射高亮
      return
    }
    lastLargeQuery = query
    matchedLines.value = []
    matchIndex.value = -1
    searchTruncated.value = false
    pendingLargeReveal = -1
    cancelAutoJump() // 旧查询的待决首跳作废（防中间查询连环跳）
    searching.value = true
    scannedLines.value = 0
    progressHits.value = 0
    scannedBytes.value = 0
    totalBytes.value = 0
    autoJumped = false
    sendSearchFile(
      ++searchSeq,
      tab.path ?? '',
      tab.encoding,
      conditions.map((c) => ({
        connector: c.connector,
        rule: c.rule,
        text: c.text,
        caseSensitive: c.caseSensitive,
      })),
    )
    refreshHighlight()
    return
  }
  // 普通文件 / 无标签：在途宿主扫描一并取消
  cancelPendingSearch()
  lastLargeQuery = ''
  const model = docs.editor?.getModel()
  if (model === null || model === undefined || hasEmptyCondition(conditions)) {
    matchedLines.value = []
  } else {
    const n = model.getLineCount()
    const lines: string[] = new Array<string>(n)
    for (let i = 1; i <= n; i++) lines[i - 1] = model.getLineContent(i)
    matchedLines.value = matchLines(conditions, lines)
  }
  matchIndex.value = -1
  refreshHighlight()
}

/** 导航前冲刷挂起的防抖重算（未变更则不动，避免无谓重置序号） */
function flushRecompute(): void {
  if (recomputeTimer !== undefined) {
    window.clearTimeout(recomputeTimer)
    recomputeTimer = undefined
    recompute()
  }
}

watch(conditions, scheduleRecompute, { deep: true })

/* 激活标签 model 变化：切标签即时重算（装饰随 createDecorationsCollection.set 落到新 model）；
 * 内容变化分支——普通文件（编辑/格式化写回）防抖重算，命中行号不漂移；
 * 大文件窗口重建即时重映射高亮 + 消费 pendingLargeReveal 补行内精确选中
 * （只读标签内容变更仅来自换窗：走 300ms 防抖会让跳转落点高亮迟到，
 * 换窗频繁时防抖持续顺延甚至永不触发） */
let contentSub: EditorDisposable | null = null

function onActiveModelContentChange(): void {
  if (docs.activeTab?.large === true) {
    refreshHighlight()
    consumeLargeReveal()
    return
  }
  scheduleRecompute()
}

/** contentSub 订阅同步（watch 回调与 onMounted 补建共用） */
function syncContentSub(m: EditorTextModel | null): void {
  contentSub?.dispose()
  contentSub = m === null ? null : m.onDidChangeContent(onActiveModelContentChange)
}

watch(
  () => docs.activeTab?.model ?? null,
  (m) => {
    syncContentSub(m)
    recompute()
  },
)
// 挂载补建在 onMounted 执行（面板 v-if 重挂载时活动标签往往已存在——先开文件
// 后开面板，懒 watch 不触发会致 contentSub 终生空挂）；不用 watch immediate：
// setup 同步回调里 recompute 会访问尚未初始化的 let（decorations 等）触发 TDZ

/* ---- 全部高亮（P4 默认开启）：命中**词级**高亮（find-word-hit，行内全部出现处的
 * 关键字底色——IDEA 默认行为）+ 大文件当前命中行 find-line-current。
 * 命中行从 model 取行内容经 lineHits 枚举区间（大文件窗口行 = 文件行同文本，
 * 换窗重映射即重算）；旧「整行底色 find-line-hit」由词级替代（更精准不糊满行） ---- */

let decorations: EditorDecorationsCollection | null = null
let currentDecorations: EditorDecorationsCollection | null = null

/** 单行词级装饰（lineNumber = model 行）：行内容枚举全部命中区间 → 装饰数组段。
 * 必须用 inlineClassName（行内文本 span）——className 是整行级字段，
 * 无 isWholeLine 时行级路径不渲染，词级高亮会静默失效 */
function wordDecorations(lineNumber: number, content: string): EditorDeltaDecoration[] {
  return lineHits(conditions, content).map((h) => ({
    range: {
      startLineNumber: lineNumber,
      startColumn: h.start + 1,
      endLineNumber: lineNumber,
      endColumn: h.start + h.length + 1,
    },
    options: { inlineClassName: 'find-word-hit' },
  }))
}

/** 词级高亮安全上限（防极端：万级命中 × 行内百次出现撑爆装饰布局）；
 * 超出仅保留行号级命中（当前行标记不受限） */
const MAX_WORD_DECORATIONS = 4000

function refreshHighlight(): void {
  const editor = docs.editor
  if (editor === null) {
    decorations = null
    currentDecorations = null
    return
  }
  if (decorations === null) decorations = editor.createDecorationsCollection()
  if (!highlightAll.value) {
    decorations.clear()
    refreshCurrentHit()
    return
  }
  const tab = docs.activeTab
  const model = editor.getModel()
  if (model === null || model === undefined) {
    decorations.clear()
    refreshCurrentHit()
    return
  }
  if (tab !== null && tab.large === true && tab.largeState !== undefined) {
    // 大文件：仅高亮落入当前窗口的命中（文件行号 → model 行号平移，v2 无占位行）
    const ls = tab.largeState
    const end = ls.startLine + ls.windowLines - 1
    const maxLine = model.getLineCount()
    const out: EditorDeltaDecoration[] = []
    for (const l0 of matchedLines.value) {
      const fileLine = l0 + 1
      if (fileLine < ls.startLine || fileLine > end) continue
      const ml = fileLine - ls.startLine + 1
      if (ml < 1 || ml > maxLine) continue
      out.push(...wordDecorations(ml, model.getLineContent(ml)))
      if (out.length >= MAX_WORD_DECORATIONS) break
    }
    decorations.set(out)
    // 换窗瞬间（setValue 同步链内）set 的装饰可能在编辑器视图重建中被丢弃
    // （decorations 应用早于新内容渲染管线）——下一帧幂等重画兜底
    if (out.length > 0) {
      window.requestAnimationFrame(() => {
        if (docs.editor !== null && docs.activeTab === tab) decorations?.set(out)
      })
    }
    diagLog('highlight', `large win=[${ls.startLine}-${end}] hits=${matchedLines.value.length} decos=${out.length}`)
    refreshCurrentHit()
    return
  }
  // 普通文件：命中行逐行枚举行内全部出现处
  const out: EditorDeltaDecoration[] = []
  for (const l of matchedLines.value) {
    const ln = l + 1
    if (ln > model.getLineCount()) break
    out.push(...wordDecorations(ln, model.getLineContent(ln)))
    if (out.length >= MAX_WORD_DECORATIONS) break
  }
  decorations.set(out)
  refreshCurrentHit()
}

/** 当前命中行整行装饰（大文件）：matchIndex 指向的文件行落当前窗口内时画
 * find-line-current；窗口外（换窗在途）清空，落窗后由 contentSub 即时路径补画 */
function refreshCurrentHit(): void {
  const editor = docs.editor
  if (editor === null) {
    currentDecorations = null
    return
  }
  if (currentDecorations === null) currentDecorations = editor.createDecorationsCollection()
  const tab = docs.activeTab
  const i = matchIndex.value
  const line0 = i >= 0 ? matchedLines.value[i] ?? -1 : -1
  if (tab === null || tab.large !== true || tab.largeState === undefined || line0 < 0) {
    currentDecorations.clear()
    return
  }
  const ls = tab.largeState
  const ml = line0 + 1 - ls.startLine + 1
  const model = editor.getModel()
  const maxLine = model === null || model === undefined ? 0 : model.getLineCount()
  if (ml < 1 || ml > maxLine || ls.windowLines <= 0) {
    currentDecorations.clear()
    return
  }
  currentDecorations.set([
    {
      range: { startLineNumber: ml, startColumn: 1, endLineNumber: ml, endColumn: 1 },
      options: { isWholeLine: true, className: 'find-line-current' },
    },
  ])
}

function toggleHighlight(): void {
  highlightAll.value = !highlightAll.value
  refreshHighlight()
}

/* ---- 导出命中行（时间线分析）：全部命中行按文件序导出为独立文档标签。
 * 大文件走宿主流式提取（磁盘权威复扫，行数/字符双上限截断）；
 * 普通文件直接取当前 model（含未保存编辑，matchedLines 即其行号） ---- */

/** 大文件提取在途（防连点重入；回包/错误均复位） */
let exportPending = false

/** 导出结果落新标签：未保存 + dirty（关闭有保存提示，用户自行择路径落盘） */
function openExtractTab(text: string, hits: number, truncated: boolean): void {
  void docs.appendTab(null, text, 'UTF-8', t('find.exportHits'), true)
  if (truncated) {
    void alertBox(tf('find.exportTruncated', hits), { kind: 'warn' })
  }
}

function exportHits(): void {
  flushRecompute() // 冲刷防抖重算，保证 matchedLines 与当前条件一致
  const tab = docs.activeTab
  if (tab === null || matchedLines.value.length === 0) {
    void alertBox(t('find.exportEmpty'), { kind: 'info' })
    return
  }
  if (tab.large === true) {
    if (exportPending || tab.path === null) return
    exportPending = true
    sendSearchFileExtract(
      tab.path,
      tab.encoding,
      conditions.map((c) => ({
        connector: c.connector,
        rule: c.rule,
        text: c.text,
        caseSensitive: c.caseSensitive,
      })),
    )
    return
  }
  const model = tab.model
  const text = matchedLines.value.map((l) => model.getLineContent(l + 1)).join('\n')
  openExtractTab(text, matchedLines.value.length, false)
}

/* ---- 命中导航：revealLineInCenter + 选中行内首个可见命中（无则光标落行首） ---- */

/** 大文件跳转的二次定位目标（文件行号，1-based）：gotoMatch 置位；
 * 窗口重建（linesRead → setValue → onDidChangeContent）后由 consumeLargeReveal
 * 消费——行内精确选中 + 居中（与普通文件同语义，异步落窗后补齐） */
let pendingLargeReveal = -1
/** 落窗不含目标的自愈重跳计数（上限 2：防文件持续被写入时 totalLines 逐跳变化狂奔） */
let revealRetries = 0

/** 行内首个命中区间（reveal 定位用；无命中返回 null）。
 * 长行折行场景必须 reveal 命中区间而非整行——revealLineInCenter 只保证行首
 * 视觉段进视口，折行/不换行长行中后段的关键字仍落屏外（需手动滚轮找词） */
function firstHitRange(model: EditorTextModel, ml: number): EditorRange | null {
  const hit = firstHit(conditions, model.getLineContent(ml))
  if (hit === null) return null
  return {
    startLineNumber: ml,
    startColumn: hit.start + 1,
    endLineNumber: ml,
    endColumn: hit.start + hit.length + 1,
  }
}

/** 行内精确选中：model 行号 → 行内首个命中选区（无命中光标落行首）；
 * 返回首个命中区间供 revealRangeInCenter 使用（无命中返回 null） */
function selectHitInLine(editor: EditorInstance, model: EditorTextModel, ml: number): EditorRange | null {
  const range = firstHitRange(model, ml)
  if (range !== null) {
    editor.setSelection(range)
    return range
  }
  editor.setPosition({ lineNumber: ml, column: 1 })
  return null
}

/** 大文件窗口重建后的跳转落点消费：目标行在窗口内 → 词级高亮补画 + 当前行带 +
 * 居中（选区清除——词级高亮已承担标记，编辑器只读选区蓝底会盖住词色）；
 * 不在（初始窗口先到等瞬态）→ 保留标记待跳转窗口落位补选 */
function consumeLargeReveal(): void {
  if (pendingLargeReveal < 0) return
  const tab = docs.activeTab
  const editor = docs.editor
  const model = editor?.getModel()
  if (
    tab === null || tab.large !== true || tab.largeState === undefined
    || editor === null || editor === undefined || model === null || model === undefined
  ) {
    return
  }
  const ls = tab.largeState
  const ml = pendingLargeReveal - ls.startLine + 1
  if (ml < 1 || ml > model.getLineCount()) {
    // 落窗不含目标行的自愈（此前唯一结局是 pendingLargeReveal 永久挂起——
    // 「跳过去不高亮/不在视口」的残余路径）：文件在查找后被外部追加（totalLines
    // 随之变大，旧 maxStart 钳出的窗口够不到目标）或首窗未落位即跳转
    // （totalLines=0 时起点恒钳 1）都会走到这里。本回包已带来最新 totalLines，
    // 以目标为中心重发换窗（loadLargeWindow 的 pending 合并保证不并发）；
    // 目标行已随截断消失（> totalLines）则放弃定位。
    if (pendingLargeReveal <= ls.totalLines && revealRetries < 2) {
      revealRetries++
      diagLog('reveal', `落窗 [${ls.startLine}-${ls.startLine + ls.windowLines - 1}] 不含目标 ${pendingLargeReveal}，按最新 totalLines=${ls.totalLines} 重跳（第 ${revealRetries} 次）`)
      docs.loadLargeWindow(pendingLargeReveal)
    } else {
      pendingLargeReveal = -1
      revealRetries = 0
    }
    return
  }
  pendingLargeReveal = -1
  revealRetries = 0
  diagLog('reveal', `consume fileLine=${ml + ls.startLine - 1} modelLine=${ml}`)
  editor.setPosition({ lineNumber: ml, column: 1 }) // 光标落行首（词级高亮标记命中）
  // reveal 命中区间（无命中退化整行）：折行长行保证关键字本体进视口
  const range = firstHitRange(model, ml)
  if (range !== null) editor.revealRangeInCenter(range)
  else editor.revealLineInCenter(ml)
  refreshHighlight() // 落窗即画词级高亮 + 当前行带 + 重映射窗口内全部命中
  // 终裁定位（双 raf）：本函数在 setValue 的 content 事件里同步执行，handleLinesRead
  // 主流程随后还会做行级 reveal + 单层 raf 校正——上面的同步精确 reveal 会被滚回
  // 行首。setTimeout(0) 不可靠（浏览器跳过渲染帧时宏任务先于 raf 执行，反被行级
  // raf 覆盖）；双 raf 内层严格排在 handleLinesRead 单层 raf 的下一帧，时序不可颠倒，
  // 确保命中区间居中成为最终视口（折行长行关键字本体可见）
  window.requestAnimationFrame(() => {
    window.requestAnimationFrame(() => {
      const ed = docs.editor
      if (ed !== null && docs.activeTab === tab) {
        // 诊断：range 实值 + 行长（怀疑超长行渲染截断/折行映射异常时对照）
        diagLog('reveal', `final ml=${ml} range=${range === null ? 'null' : `${range.startColumn}-${range.endColumn}`} lineLen=${model.getLineContent(ml).length}`)
        if (range !== null) ed.revealRangeInCenter(range)
        else ed.revealLineInCenter(ml)
        const vr = ed.getVisibleRanges()
        diagLog('reveal', `after visible=[${vr.map((r) => `${r.startLineNumber}-${r.endLineNumber}`).join(',')}]`)
      }
    })
  })
}

function gotoMatch(line0: number): void {
  const editor = docs.editor
  const tab = docs.activeTab
  // 大文件：命中在当前窗口内免换窗直落（光标落行 + 居中，词级高亮承担标记——
  // 只读编辑器选区蓝底会盖词色）；窗口外以命中行为中心开窗，落窗后经
  // pendingLargeReveal 补定位（selectHitInLine 不再用于大文件）
  if (tab !== null && tab.large === true && tab.largeState !== undefined) {
    const ls = tab.largeState
    const model = editor?.getModel()
    const ml = line0 + 1 - ls.startLine + 1
    if (
      editor !== null && editor !== undefined && model !== null && model !== undefined
      && ls.windowLines > 0 && ml >= 1 && ml <= model.getLineCount()
    ) {
      diagLog('goto', `in-window line0=${line0} ml=${ml}`)
      editor.setPosition({ lineNumber: ml, column: 1 })
      // reveal 命中区间（折行长行关键字本体进视口；无命中退化整行）
      const hitRange = firstHitRange(model, ml)
      if (hitRange !== null) editor.revealRangeInCenter(hitRange)
      else editor.revealLineInCenter(ml)
      refreshHighlight()
      return
    }
    diagLog('goto', `load-window line0=${line0}（当前窗 [${ls.startLine}-${ls.startLine + ls.windowLines - 1}] 不含命中）`)
    pendingLargeReveal = line0 + 1
    revealRetries = 0
    docs.loadLargeWindow(line0 + 1)
    return
  }
  const model = editor?.getModel()
  if (editor === null || editor === undefined || model === null || model === undefined) return
  const lineNumber = line0 + 1
  const hitRange = selectHitInLine(editor, model, lineNumber)
  if (hitRange !== null) editor.revealRangeInCenter(hitRange)
  else editor.revealLineInCenter(lineNumber)
}

function step(delta: number): void {
  const n = matchedLines.value.length
  if (n === 0) return
  pushHistory() // P3：命中导航即视为一次查找执行，记录条件历史
  const cur = matchIndex.value
  matchIndex.value = cur < 0 ? (delta > 0 ? 0 : n - 1) : (((cur + delta) % n) + n) % n
  gotoMatch(matchedLines.value[matchIndex.value])
}

function gotoNext(): void {
  flushRecompute()
  step(1)
}

function gotoPrev(): void {
  flushRecompute()
  step(-1)
}

/* ---- 展示 ---- */

/** 诊断开关（与宿主 CRABPAD_DIAG 同名约定；面板内 Ctrl+Alt+D 切换 / localStorage
 * crabpad-diag=1 常开）：高亮链路各环节打点，现场排查「搜索到但不亮」类问题。
 * 用 info 级（DevTools 默认过滤器可见）且随开随读（切换后即时生效，无需重启） */
let diagOn = false
try {
  diagOn = window.localStorage.getItem('crabpad-diag') === '1'
} catch {
  /* 存储禁用：仅键盘切换可用 */
}

function diagLog(tag: string, detail: string): void {
  if (diagOn) console.info(`[find:${tag}] ${detail}`)
}

const hasEmpty = computed(() => hasEmptyCondition(conditions))
const summaryText = computed(() => describeLocalized(conditions))

/** IDEA 风格内嵌计数（主查找行字段右端）：i/n 形式；扫描中显示已到命中数 + 省略号；
 * 零命中独立 zero 类（红字） */
const countText = computed(() => {
  if (hasEmpty.value) return ''
  if (searching.value) return `${Math.max(progressHits.value, matchedLines.value.length)}…`
  const n = matchedLines.value.length
  const i = matchIndex.value
  return i < 0 ? `${n}` : `${i + 1}/${n}`
})
const countZero = computed(() => !hasEmpty.value && !searching.value && matchedLines.value.length === 0)

/** 扫描进度百分比（按已扫字节/文件总字节；旧宿主无字节字段或尚无进度 → null = 不定态滑条） */
const scanProgressPct = computed((): number | null => {
  if (totalBytes.value <= 0 || scannedBytes.value <= 0) return null
  return Math.min(99.9, (scannedBytes.value / totalBytes.value) * 100)
})
/** 进度行文案：有字节进度显示百分比，否则回退行数口径（旧宿主兼容） */
const scanningText = computed(() => {
  const hits = Math.max(progressHits.value, matchedLines.value.length)
  const pct = scanProgressPct.value
  if (pct !== null) return tf('find.scanningProgress', pct.toFixed(0), hits)
  return tf('find.scanning', scannedLines.value.toLocaleString(), hits)
})

const statusText = computed(() => {
  if (hasEmpty.value) return t('find.emptyPrompt')
  if (searching.value) {
    // 扫描中（大文件后台查找）：已到批次可先跳转，显示进度而非等待；
    // 命中数取批次已合并数与宿主进度数的较大者（进度 65536 行一报，批次首命中即到）
    const hits = Math.max(progressHits.value, matchedLines.value.length)
    return tf('find.scanning', scannedLines.value.toLocaleString(), hits)
  }
  const n = matchedLines.value.length
  if (n === 0) return t('find.noMatch')
  const i = matchIndex.value
  const trunc = searchTruncated.value ? t('find.truncated') : ''
  return i < 0 ? tf('find.totalHits', n, trunc) : tf('find.posOf', i + 1, n, n, trunc)
})

function close(): void {
  ui.findPanelVisible = false
}

/* ---- 键盘：面板内 Enter/Shift+Enter 导航（仅输入类控件）；全局 Esc 关闭 ---- */

function onPanelKeydown(ev: KeyboardEvent): void {
  // Ctrl+Alt+D：切换高亮链路诊断打点（F12 Console 即看 [find:*] 输出）
  if (ev.ctrlKey && ev.altKey && (ev.code === 'KeyD' || ev.key === 'd' || ev.key === 'D')) {
    ev.preventDefault()
    diagOn = !diagOn
    try {
      window.localStorage.setItem('crabpad-diag', diagOn ? '1' : '0')
    } catch {
      /* 存储禁用：仅本次会话生效 */
    }
    diagLog('diag', `诊断已${diagOn ? '开启' : '关闭'}——搜索关键字后把 [find:*] 日志发回`)
    return
  }
  const t = ev.target
  if (
    ev.key === 'Enter'
    && t instanceof HTMLElement
    && (t.tagName === 'INPUT' || t.tagName === 'SELECT')
  ) {
    ev.preventDefault()
    if (ev.shiftKey) gotoPrev()
    else gotoNext()
  }
}

function onWindowKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape' && !ev.defaultPrevented && !ui.settingsOpen) {
    ev.preventDefault()
    close()
  }
}

/** 聚焦首个条件输入（面板打开 / 已开时 Ctrl+F / 菜单再次唤起） */
function focusFirstInput(): void {
  const el = rootEl.value?.querySelector<HTMLInputElement>('input[type="text"]')
  el?.focus()
}

watch(() => ui.findFocusTick, focusFirstInput)

/** searchProgress / searchResult / 查找 IO 错误回包（P4 后台化）：
 * 宿主行号 1-based → 内部 0-based 统一；seq 不等的迟到回包、非当前大文件标签丢弃。
 * 增量批次顺序合并（行号升序，先到批次即可跳转）；首批自动定位到首个命中
 * （后台返回行号 → 前台自动跳转，一次查询仅首跳，用户先导航则不抢跳）。 */
function onHostMsg(msg: HostMessage): void {
  if (msg.t === 'searchProgress') {
    if (msg.seq !== searchSeq) return
    scannedLines.value = msg.scannedLines
    progressHits.value = msg.hits
    scannedBytes.value = msg.scannedBytes ?? 0
    totalBytes.value = msg.totalBytes ?? 0
    return
  }
  if (msg.t === 'fileIOError' && msg.op === 'extract') {
    // 导出失败（读盘错误等）：复位在途 + 提示
    exportPending = false
    void alertBox(msg.error, { kind: 'error' })
    return
  }
  if (msg.t === 'searchExtractResult') {
    if (!exportPending) return // 非本面板在途的迟到回包（防御）
    exportPending = false
    diagLog('export', `hits=${msg.hits} truncated=${msg.truncated} chars=${msg.text.length}`)
    openExtractTab(msg.text, msg.hits, msg.truncated)
    return
  }
  if (msg.t === 'fileIOError' && msg.op === 'search') {
    // 扫描失败（App.vue 弹提示）：终结扫描中状态 + 复位字节进度，保留已到批次可继续跳转
    if (searching.value) {
      searching.value = false
      scannedLines.value = 0
      progressHits.value = 0
      scannedBytes.value = 0
      totalBytes.value = 0
    }
    return
  }
  if (msg.t !== 'searchResult') return
  if (msg.seq !== searchSeq) return
  const tab = docs.activeTab
  if (tab === null || tab.large !== true || tab.path !== msg.path) return
  if (msg.lines.length > 0) {
    matchedLines.value = matchedLines.value.concat(msg.lines.map((l) => l - 1))
    diagLog('batch', `seq=${msg.seq} +${msg.lines.length} first=${msg.lines[0]} done=${msg.done}`)
    if (!autoJumped && matchIndex.value < 0) {
      // 终包即条件稳定：立即首跳；批次间隔防抖 250ms（输入期不连环跳）
      scheduleAutoJump(matchedLines.value[0], msg.done)
    }
  }
  if (msg.done) {
    searching.value = false
    scannedLines.value = 0
    progressHits.value = 0
    scannedBytes.value = 0
    totalBytes.value = 0
    searchTruncated.value = msg.truncated
  }
  refreshHighlight()
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown)
  offHostMessages = onHostMessage(onHostMsg)
  loadHistory() // P3：历史装载（localStorage，应用级）
  // 挂载补建 contentSub（先开文件后开面板场景；onMounted 时全部 let 已初始化，无 TDZ）
  syncContentSub(docs.activeTab?.model ?? null)
  recompute()
  focusFirstInput()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown)
  if (recomputeTimer !== undefined) window.clearTimeout(recomputeTimer)
  cancelAutoJump()
  cancelPendingSearch() // 面板关闭：停宿主扫描（无回包，静默）
  offHostMessages?.()
  offHostMessages = null
  contentSub?.dispose()
  contentSub = null
  decorations?.clear()
  decorations = null
  currentDecorations?.clear()
  currentDecorations = null
  pendingLargeReveal = -1
})
</script>

<template>
  <div ref="rootEl" class="find-panel" @keydown="onPanelKeydown">
    <div v-for="(c, i) in conditions" :key="c.id" class="find-cond" :class="{ main: i === 0 }">
      <AppSelect
        v-if="i > 0"
        class="find-conn"
        :title="t('find.connTitle')"
        :value="c.connector ?? 'and'"
        :options="connectorOptions"
        @update:value="onConnectorChange(c, $event)"
      />

      <AppSelect
        class="find-rule"
        :value="c.rule"
        :options="ruleOptions"
        @update:value="onRuleChange(c, $event)"
      />

      <div class="find-field">
        <svg v-if="i === 0" class="find-glass" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="11" cy="11" r="8" /><path d="m21 21-4.3-4.3" />
        </svg>
        <input v-model="c.text" type="text" :placeholder="t('find.placeholder')" spellcheck="false" />
        <span v-if="i === 0" class="find-count" :class="{ zero: countZero, scanning: searching }" :title="statusText">
          {{ countText }}
        </span>
        <button
          type="button"
          class="find-inbtn"
          :class="{ on: c.caseSensitive }"
          :title="t('find.caseTitle')"
          @click="toggleCase(c)"
        >Aa</button>
      </div>

      <template v-if="i === 0">
        <button
          type="button"
          class="find-icon-btn"
          :title="t('find.prev')"
          :disabled="hasEmpty || matchedLines.length === 0"
          @click="gotoPrev"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6" /></svg>
        </button>
        <button
          type="button"
          class="find-icon-btn"
          :title="t('find.next')"
          :disabled="hasEmpty || matchedLines.length === 0"
          @click="gotoNext"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6" /></svg>
        </button>
        <button
          type="button"
          class="find-icon-btn"
          :class="{ on: highlightAll }"
          :title="t('find.highlightAll')"
          :disabled="hasEmpty || matchedLines.length === 0"
          @click="toggleHighlight"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 11-6 6v3h9l3-3" /><path d="m22 12-4.6 4.6a2 2 0 0 1-2.83 0l-1.4-1.4a2 2 0 0 1 0-2.83L18 8" /></svg>
        </button>
        <button
          type="button"
          class="find-icon-btn"
          :title="t('find.exportHitsTitle')"
          :disabled="hasEmpty || matchedLines.length === 0 || searching"
          @click="exportHits"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" /><path d="M14 2v6h6" /><path d="M12 18v-6" /><path d="m9 15 3 3 3-3" /></svg>
        </button>
        <button type="button" class="find-icon-btn" :title="t('find.close')" @click="close">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18" /><path d="m6 6 12 12" /></svg>
        </button>
      </template>
      <button
        v-else
        type="button"
        class="find-icon-btn cond-remove"
        :title="t('find.removeCond')"
        @click="removeCondition(i)"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18" /><path d="m6 6 12 12" /></svg>
      </button>
    </div>

    <AppButton size="tiny" dashed style="align-self: flex-start" @click="addCondition">{{ t('find.add') }}</AppButton>

    <!-- 大文件后台扫描进度行（2026-09-21 重做：spinner + 字节比例进度条 + 百分比 + 停止钮，
         替代原单行灰字呼吸提示——扫描状态一眼可辨；批次到达即可先行跳转） -->
    <div v-if="searching" class="find-progress">
      <div class="find-progress-head">
        <span class="find-progress-spinner"></span>
        <span class="find-progress-label">{{ scanningText }}</span>
        <span v-if="scanProgressPct !== null" class="find-progress-pct">{{ scanProgressPct.toFixed(0) }}%</span>
        <button
          type="button"
          class="find-progress-stop"
          :title="t('find.cancelSearch')"
          @click="cancelPendingSearch"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="6" width="12" height="12" rx="1.5" /></svg>
        </button>
      </div>
      <div class="find-progress-track">
        <div v-if="scanProgressPct !== null" class="find-progress-fill" :style="{ width: scanProgressPct + '%' }"></div>
        <div v-else class="find-progress-fill indeterminate"></div>
      </div>
    </div>

    <div class="find-meta">
      <span v-if="!searching" class="find-status">{{ statusText }}</span>
      <span v-if="!hasEmpty" class="find-summary" :title="summaryText">{{ summaryText }}</span>
      <span class="find-hint">{{ t('find.hint') }}</span>
    </div>

    <div v-if="history.length > 0" class="find-history">
      <button type="button" class="find-history-toggle" @click="historyOpen = !historyOpen">
        {{ tf('find.history', history.length) }}{{ historyOpen ? '▾' : '▸' }}
      </button>
      <div v-if="historyOpen" class="find-history-chips">
        <button
          v-for="(h, i) in history"
          :key="i"
          type="button"
          class="find-chip"
          :title="h.summary"
          @click="applyHistory(h)"
        >{{ h.summary }}</button>
      </div>
    </div>
  </div>
</template>
