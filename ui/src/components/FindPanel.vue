<script setup lang="ts">
/** 多条件查找面板（P2 Task 6）：汉字规则组合（包含/不包含/开头是/结尾是/整词匹配 ×
 * 并且/或者/排除），SQL 多条件拼接式逐行编辑；引擎为纯函数 find/engine.ts（行级匹配、零正则）。
 * 非模态：条件变更 300ms 防抖重算；Enter 下一个 / Shift+Enter 上一个 / Esc 关闭；
 * 全部高亮 = 命中行整行装饰（styles.css .find-line-hit）；Ctrl+F 由 App.vue 捕获期拦截切换。
 * 编辑器实例复用 documents store 的 docs.editor（EditorHost 注册），不经新访问器。 */

import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import {
  CONNECTOR_OPTIONS,
  RULE_OPTIONS,
  describe,
  firstHit,
  hasEmptyCondition,
  matchLines,
  type Connector,
  type FindCondition,
  type Rule,
} from '../find/engine'
import { useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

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

/* ---- 匹配计算：条件变更防抖重算；切标签/内容变更即时或防抖重算 ---- */

const matchedLines = ref<number[]>([])
/** 当前命中序号（-1 = 尚未跳转，仅显示总数） */
const matchIndex = ref(-1)
const highlightAll = ref(false)
const rootEl = ref<HTMLElement | null>(null)

let recomputeTimer: number | undefined

function scheduleRecompute(): void {
  if (recomputeTimer !== undefined) window.clearTimeout(recomputeTimer)
  recomputeTimer = window.setTimeout(() => {
    recomputeTimer = undefined
    recompute()
  }, 300)
}

function recompute(): void {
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
const summaryText = computed(() => describe(conditions))
const statusText = computed(() => {
  if (hasEmpty.value) return '请填写条件文本'
  const n = matchedLines.value.length
  if (n === 0) return '无匹配'
  const i = matchIndex.value
  return i < 0 ? `共 ${n} 行命中` : `第 ${i + 1}/${n} 处 · 共 ${n} 行命中`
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

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown)
  recompute()
  focusFirstInput()
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown)
  if (recomputeTimer !== undefined) window.clearTimeout(recomputeTimer)
  contentSub?.dispose()
  contentSub = null
  decorations?.clear()
  decorations = null
})
</script>

<template>
  <div ref="rootEl" class="find-panel" @keydown="onPanelKeydown">
    <div v-for="(c, i) in conditions" :key="c.id" class="find-cond">
      <select
        v-if="i > 0"
        class="find-conn"
        title="与上一条件的组合方式"
        :value="c.connector ?? 'and'"
        @change="onConnectorChange(c, $event)"
      >
        <option v-for="o in CONNECTOR_OPTIONS" :key="o.value" :value="o.value">{{ o.label }}</option>
      </select>
      <span v-else class="find-lead">查找</span>

      <select class="find-rule" :value="c.rule" @change="onRuleChange(c, $event)">
        <option v-for="o in RULE_OPTIONS" :key="o.value" :value="o.value">{{ o.label }}</option>
      </select>

      <input v-model="c.text" type="text" placeholder="条件文本" spellcheck="false" />

      <select
        class="find-case"
        title="是否区分大小写"
        :value="c.caseSensitive ? 'sensitive' : 'insensitive'"
        @change="onCaseChange(c, $event)"
      >
        <option value="insensitive">不区分</option>
        <option value="sensitive">区分</option>
      </select>

      <button type="button" class="cond-remove" title="移除此条件" @click="removeCondition(i)">&#x2715;</button>
    </div>

    <button type="button" class="btn find-add" @click="addCondition">+ 添加条件</button>

    <div v-if="!hasEmpty" class="find-summary" :title="summaryText">{{ summaryText }}</div>

    <div class="find-toolbar">
      <span class="find-status">{{ statusText }}</span>
      <button type="button" class="btn" :disabled="hasEmpty || matchedLines.length === 0" @click="gotoPrev">
        &#x2191; 上一个
      </button>
      <button type="button" class="btn" :disabled="hasEmpty || matchedLines.length === 0" @click="gotoNext">
        &#x2193; 下一个
      </button>
      <button
        type="button"
        class="btn"
        :class="{ on: highlightAll }"
        :disabled="hasEmpty || matchedLines.length === 0"
        @click="toggleHighlight"
      >
        全部高亮
      </button>
      <button type="button" class="btn" @click="close">关闭</button>
      <span class="find-hint">按行匹配 · 不支持跨行</span>
    </div>
  </div>
</template>
