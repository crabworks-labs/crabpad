<script setup lang="ts">
/** 多条件查找面板（P2 Task 6）：汉字规则组合（包含/不包含/开头是/结尾是/整词匹配 ×
 * 并且/或者/排除），SQL 多条件拼接式逐行编辑；引擎为纯函数 find/engine.ts（行级匹配、零正则）。
 * 非模态：条件变更 300ms 防抖重算；Enter 下一个 / Shift+Enter 上一个 / Esc 关闭；
 * 全部高亮 = 命中行整行装饰（styles.css .find-line-hit）；Ctrl+F 由 App.vue 捕获期拦截切换
 * （Monaco 内置 Ctrl+F 亦被 EditorHost addCommand 接管，内置部件不弹出）。
 * P3 查找历史：命中导航即记录条件组快照（describe() 摘要去重置顶，≤8 条，
 * localStorage 持久化，应用级共享）；「历史」折叠行点击 chip 回填条件。
 * 编辑器实例复用 documents store 的 docs.editor（EditorHost 注册），不经新访问器。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { onHostMessage, sendSearchFile } from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import {
  CONNECTOR_OPTIONS,
  RULE_OPTIONS,
  firstHit,
  hasEmptyCondition,
  matchLines,
  type Connector,
  type FindCondition,
  type Rule,
} from '../find/engine'
import { t, tf } from '../i18n'
import { useDocuments } from '../stores/documents'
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

/* ---- select 显式转类型（v-model 会把 option 值收窄成 string） ---- */

function onConnectorChange(c: FindCondition, ev: Event): void {
  c.connector = (ev.target as HTMLSelectElement).value as Connector
}

function onRuleChange(c: FindCondition, ev: Event): void {
  c.rule = (ev.target as HTMLSelectElement).value as Rule
}

function onCaseChange(c: FindCondition, ev: Event): void {
  c.caseSensitive = (ev.target as HTMLSelectElement).value === 'sensitive'
}

/* ---- 匹配计算：条件变更防抖重算；切标签/内容变更即时或防抖重算。
 * P3 Task 6：激活标签为大文件时改走宿主流式查找（searchFile → searchResult，
 * 宿主语义与本地引擎镜像）；普通文件维持内存引擎。 ---- */

const matchedLines = ref<number[]>([])
/** 当前命中序号（-1 = 尚未跳转，仅显示总数） */
const matchIndex = ref(-1)
/** 流式查找被 10000 上限截断（searchResult 回包写入） */
const searchTruncated = ref(false)
const highlightAll = ref(false)
const rootEl = ref<HTMLElement | null>(null)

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
      matchedLines.value = []
      matchIndex.value = -1
      searchTruncated.value = false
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
    sendSearchFile(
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
 * 内容变化（编辑/格式化写回）防抖重算，命中行号不漂移 */
let contentSub: MonacoDisposable | null = null

watch(
  () => docs.activeTab?.model ?? null,
  (m) => {
    contentSub?.dispose()
    contentSub = m === null ? null : m.onDidChangeContent(scheduleRecompute)
    recompute()
  },
)

/* ---- 全部高亮：命中行整行装饰（collection.set 整体替换，toggle off 清空） ---- */

let decorations: MonacoDecorationsCollection | null = null

function refreshHighlight(): void {
  const editor = docs.editor
  if (editor === null) {
    decorations = null
    return
  }
  if (decorations === null) decorations = editor.createDecorationsCollection()
  if (!highlightAll.value) {
    decorations.clear()
    return
  }
  const tab = docs.activeTab
  const model = editor.getModel()
  if (tab !== null && tab.large === true && tab.largeState !== undefined && model !== null) {
    // 大文件：仅高亮落入当前窗口的命中（文件行号 → model 行号，含顶部占位行偏移）
    const ls = tab.largeState
    const topPad = ls.startLine > 1 ? 1 : 0
    const end = ls.startLine + ls.windowLines - 1
    const maxLine = model.getLineCount()
    decorations.set(
      matchedLines.value
        .filter((l0) => l0 + 1 >= ls.startLine && l0 + 1 <= end)
        .map((l0) => l0 + 1 - ls.startLine + 1 + topPad)
        .filter((ml) => ml >= 1 && ml <= maxLine)
        .map((ml) => ({
          range: { startLineNumber: ml, startColumn: 1, endLineNumber: ml, endColumn: 1 },
          options: { isWholeLine: true, className: 'find-line-hit' },
        })),
    )
    return
  }
  decorations.set(
    matchedLines.value.map((l) => ({
      range: { startLineNumber: l + 1, startColumn: 1, endLineNumber: l + 1, endColumn: 1 },
      options: { isWholeLine: true, className: 'find-line-hit' },
    })),
  )
}

function toggleHighlight(): void {
  highlightAll.value = !highlightAll.value
  refreshHighlight()
}

/* ---- 命中导航：revealLineInCenter + 选中行内首个可见命中（无则光标落行首） ---- */

function gotoMatch(line0: number): void {
  const editor = docs.editor
  const tab = docs.activeTab
  // 大文件：加载以命中行为中心的窗口（v1 不做行内精确选中——窗口重建异步，
  // 精确列定位需回包后二次定位，超出本期；reveal 到行即可）
  if (tab !== null && tab.large === true) {
    docs.loadLargeWindow(line0 + 1)
    return
  }
  const model = editor?.getModel()
  if (editor === null || editor === undefined || model === null || model === undefined) return
  const lineNumber = line0 + 1
  const hit = firstHit(conditions, model.getLineContent(lineNumber))
  if (hit !== null) {
    editor.setSelection({
      startLineNumber: lineNumber,
      startColumn: hit.start + 1,
      endLineNumber: lineNumber,
      endColumn: hit.start + hit.length + 1,
    })
  } else {
    editor.setPosition({ lineNumber, column: 1 })
  }
  editor.revealLineInCenter(lineNumber)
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

const hasEmpty = computed(() => hasEmptyCondition(conditions))
const summaryText = computed(() => describeLocalized(conditions))
const statusText = computed(() => {
  if (hasEmpty.value) return t('find.emptyPrompt')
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

/** searchResult 回包（P3 Task 6）：宿主行号 1-based → 内部 0-based 统一；
 * 非当前大文件标签的迟到回包丢弃 */
function onHostMsg(msg: HostMessage): void {
  if (msg.t !== 'searchResult') return
  const tab = docs.activeTab
  if (tab === null || tab.large !== true || tab.path !== msg.path) return
  matchedLines.value = msg.lines.map((l) => l - 1)
  searchTruncated.value = msg.truncated
  matchIndex.value = -1
  refreshHighlight()
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown)
  offHostMessages = onHostMessage(onHostMsg)
  loadHistory() // P3：历史装载（localStorage，应用级）
  recompute()
  focusFirstInput()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown)
  if (recomputeTimer !== undefined) window.clearTimeout(recomputeTimer)
  offHostMessages?.()
  offHostMessages = null
  contentSub?.dispose()
  contentSub = null
  decorations?.clear()
  decorations = null
})
</script>

<template>
  <div ref="rootEl" class="find-panel" @keydown="onPanelKeydown">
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

    <div v-for="(c, i) in conditions" :key="c.id" class="find-cond">
      <select
        v-if="i > 0"
        class="find-conn"
        :title="t('find.connTitle')"
        :value="c.connector ?? 'and'"
        @change="onConnectorChange(c, $event)"
      >
        <option v-for="o in CONNECTOR_OPTIONS" :key="o.value" :value="o.value">{{ t(`conn.${o.value}`) }}</option>
      </select>
      <span v-else class="find-lead">{{ t('find.lead') }}</span>

      <select class="find-rule" :value="c.rule" @change="onRuleChange(c, $event)">
        <option v-for="o in RULE_OPTIONS" :key="o.value" :value="o.value">{{ t(`rule.${o.value}`) }}</option>
      </select>

      <input v-model="c.text" type="text" :placeholder="t('find.placeholder')" spellcheck="false" />

      <select
        class="find-case"
        :title="t('find.caseTitle')"
        :value="c.caseSensitive ? 'sensitive' : 'insensitive'"
        @change="onCaseChange(c, $event)"
      >
        <option value="insensitive">{{ t('find.caseInsensitive') }}</option>
        <option value="sensitive">{{ t('find.caseSensitive') }}</option>
      </select>

      <button type="button" class="cond-remove" :title="t('find.removeCond')" @click="removeCondition(i)">&#x2715;</button>
    </div>

    <button type="button" class="btn find-add" @click="addCondition">{{ t('find.add') }}</button>

    <div v-if="!hasEmpty" class="find-summary" :title="summaryText">{{ summaryText }}</div>

    <div class="find-toolbar">
      <span class="find-status">{{ statusText }}</span>
      <button type="button" class="btn" :disabled="hasEmpty || matchedLines.length === 0" @click="gotoPrev">
        {{ t('find.prev') }}
      </button>
      <button type="button" class="btn" :disabled="hasEmpty || matchedLines.length === 0" @click="gotoNext">
        {{ t('find.next') }}
      </button>
      <button
        type="button"
        class="btn"
        :class="{ on: highlightAll }"
        :disabled="hasEmpty || matchedLines.length === 0"
        @click="toggleHighlight"
      >
        {{ t('find.highlightAll') }}
      </button>
      <button type="button" class="btn" @click="close">{{ t('find.close') }}</button>
      <span class="find-hint">{{ t('find.hint') }}</span>
    </div>
  </div>
</template>
