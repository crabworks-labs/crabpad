<script lang="ts">
// 跨面板挂载递增：旧面板后台扫描的迟到回包不得命中新面板。
let nextPreviewId = 0
</script>

<script setup lang="ts">
/** 跨文件查找/替换面板（P4 Find in Files，N++ 对齐）：
 * 单模式串 + 大小写/整词选项 + 通配过滤器（如 *.md;*.txt，空 = 全部）；
 * 宿主递归扫描（searchInFiles → searchInFilesResult），结果按文件分组、
 * 命中行预览（pattern 段高亮），点击行 = 打开文件并定位（docs.openAndReveal，
 * 大文件自动走只读窗口）；替换前置确认，宿主逐文件留底备份（崩溃恢复目录）。
 * 目录来源：工作区根 / 当前文件目录 / 浏览按钮（pickFolder）。
 * 组件形态（naive 批次二）：主行动钮 `.sif-go`（查找/替换两行）改
 * `AppButton size="small" type="primary"`，第八/九批定案的「空关键词=描边幽灵 /
 * 输入后=实心」两档用 naive 自己的 `:dashed="!canSearch"` 复现（`n-button--dashed`
 * 在随包表里）；`.sif-browse`（浏览…）改 `AppButton size="tiny"`。留 chrome 的族：
 * `sif-tog`「Aa / 整词」（`.on` 点亮态的分段 pill，naive 无对应类）、`sif-ibtn` /
 * `sif-close`（纯 SVG 字形钮）、`sif-scope-chip` / `sif-filter-chip`（摘要胶囊）；
 * 两个输入框留原生 `<input>`（宿主表单焦点管线按原生控件建模）。 */

import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { AppButton } from 'crabpad-ui'
import {
  onHostMessage,
  sendPickFolder,
  sendReplaceInFiles,
  sendSearchInFiles,
  sendSearchInFilesCancel,
} from '../bridge/client'
import type { HostMessage, SearchInFilesResultMessage } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'
import { basename, useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

const docs = useDocuments()
const ui = useUi()

const root = ref('')
const pattern = ref('')
const replacement = ref('')
const caseSensitive = ref(false)
const wholeWord = ref(false)
const filters = ref('')

const searching = ref(false)
const replacing = ref(false)
const results = ref<SearchInFilesResultMessage['results']>([])
const searched = ref(false)
const truncated = ref(false)
const scanned = ref(0)
const skipped = ref(0)
const previewId = ref<number | null>(null)
const confirming = ref(false)
let pendingSearch: number | null = null
let pendingReplace: number | null = null
let confirmationRevision = 0

function invalidatePreview(): void {
  if (pendingSearch !== null) sendSearchInFilesCancel(pendingSearch)
  previewId.value = null
  pendingSearch = null
  searching.value = false
  searched.value = false
  results.value = []
  truncated.value = false
  confirmationRevision++
}

// 同一 tick 改回原值也必须失效。替换词不影响查找，但会改变已经弹出的确认。
watch([root, pattern, caseSensitive, wholeWord, filters], invalidatePreview, { flush: 'sync' })
watch(replacement, () => { confirmationRevision++ }, { flush: 'sync' })

const replaceOpen = ref(false)
const scopeOpen = ref(false)
const rootEl = ref<HTMLElement | null>(null)
const patternEl = ref<HTMLInputElement | null>(null)
const replaceEl = ref<HTMLInputElement | null>(null)
let offHost: (() => void) | null = null

/** 面板打开时默认目录：工作区根 → 当前文件目录 → 空 */
function defaultRoot(): string {
  if (ui.workspaceRoot !== null) return ui.workspaceRoot
  const p = docs.activeTab?.path ?? null
  if (p === null) return ''
  const i = Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/'))
  return i > 0 ? p.slice(0, i) : ''
}

watch(
  () => ui.searchFilesVisible,
  (visible) => {
    if (!visible) { invalidatePreview(); return }
    if (root.value === '') root.value = defaultRoot()
    focusPattern()
  },
)

/** 面板内受控输入的聚焦请求（打开/Ctrl+Shift+F 再次唤起） */
watch(
  () => ui.searchFilesFocusTick,
  () => {
    if (ui.searchFilesVisible) focusPattern()
  },
)

function focusPattern(): void {
  // 原生 renderer 的假 DOM 没有 querySelector 语义，优先走模板 ref；
  // 浏览器（Vite HMR/回归）下两者等价。
  if (patternEl.value) {
    patternEl.value.focus()
    return
  }
  rootEl.value?.querySelector<HTMLInputElement>('input.sif-pattern')?.focus()
}

function parseFilters(): string[] {
  return filters.value
    .split(/[;；]/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}

const canSearch = computed(() => pattern.value.trim() !== '')

/** 查找根为空时回落到工作区根/当前文件目录；都没有则让用户选目录 */
function ensureRoot(): boolean {
  if (root.value.trim() !== '') return true
  const dir = defaultRoot()
  if (dir === '') return false
  root.value = dir
  return true
}

/** 选完目录后要接着执行的动作（runSearch 入口不因缺目录而丢失意图） */
let searchAfterPick = false

function runSearch(): void {
  if (!canSearch.value || searching.value || replacing.value || confirming.value) return
  if (!ensureRoot()) {
    searchAfterPick = true
    browse()
    return
  }
  invalidatePreview()
  searching.value = true
  pendingSearch = ++nextPreviewId
  sendSearchInFiles(root.value.trim(), pattern.value, caseSensitive.value, wholeWord.value, parseFilters(), pendingSearch)
}

const canReplace = computed(() => previewId.value !== null && !confirming.value && !replacing.value)

async function runReplace(): Promise<void> {
  const id = previewId.value
  if (id === null || !canReplace.value || !ui.searchFilesVisible) return
  const args = [root.value.trim(), pattern.value, replacement.value, caseSensitive.value,
    wholeWord.value, parseFilters(), id] as const
  const revision = confirmationRevision
  const fields = [results.value.length, totalHits.value, args[1], args[2]]
  // 一次性插值：用户输入的 "$&" / "{3}" 也是普通文本，不应在确认框中再次展开。
  const msg = `${t('sif.dir')}: ${args[0]}\n` +
    t('sif.confirm').replace(/\{([0-3])\}/g, (_, key: string) => String(fields[Number(key)]))
  confirming.value = true
  try {
    if (!(await confirmBox(msg, { kind: 'warn', confirmLabel: t('common.continue'), danger: true }))) return
    if (revision !== confirmationRevision || previewId.value !== id || !ui.searchFilesVisible) return
    invalidatePreview()
    replacing.value = true
    pendingReplace = id
    sendReplaceInFiles(...args)
  } finally {
    confirming.value = false
  }
}

const totalHits = computed(() => results.value.reduce((acc, f) => acc + (f.occurrences ?? f.hits.length), 0))

/** 主行右侧的命中计数（参考设计的 0/0 位）：未搜索留白，搜索中省略号 */
const counterText = computed(() => {
  if (searching.value) return '…'
  return searched.value ? String(totalHits.value) : ''
})

/** 目录 chip 的短标签：优先目录名，根目录（如 C:\）回退完整路径 */
const scopeLabel = computed(() => {
  const r = root.value.trim().replace(/[\\/]+$/, '')
  if (r === '') return t('sif.chooseDir')
  return basename(r) || r
})
const scopeTitle = computed(() => root.value.trim() || t('sif.chooseDir'))

const statusText = computed(() => {
  if (searching.value) return t('sif.searchingStatus')
  if (results.value.length === 0) return ''
  const parts = [
    tf('sif.status', results.value.length, totalHits.value, scanned.value),
  ]
  if (skipped.value > 0) parts.push(tf('sif.skipped', skipped.value))
  if (truncated.value) parts.push(t('sif.truncated'))
  return parts.join(' · ')
})

/** 文件头副标题：相对查找根的目录（同名的多目录文件才分辨得开） */
function relDir(path: string): string {
  const cut = (s: string): string => {
    const i = Math.max(s.lastIndexOf('\\'), s.lastIndexOf('/'))
    return i > 0 ? s.slice(0, i) : ''
  }
  const dir = cut(path)
  const rootTrim = root.value.trim().replace(/[\\/]+$/, '')
  if (rootTrim !== '' && dir.toLowerCase().startsWith(rootTrim.toLowerCase())) {
    return dir.slice(rootTrim.length).replace(/^[\\/]+/, '')
  }
  return dir
}

/** 命中行预览：pattern 段 <mark> 高亮（大小写语义与查找一致） */
function highlight(text: string): { seg: string; hit: boolean }[] {
  const out: { seg: string; hit: boolean }[] = []
  const hay = caseSensitive.value ? text : text.toLowerCase()
  const needle = caseSensitive.value ? pattern.value : pattern.value.toLowerCase()
  let cursor = 0
  while (needle !== '') {
    const idx = hay.indexOf(needle, cursor)
    if (idx < 0) break
    if (idx > cursor) out.push({ seg: text.slice(cursor, idx), hit: false })
    out.push({ seg: text.slice(idx, idx + needle.length), hit: true })
    cursor = idx + needle.length
  }
  if (cursor < text.length) out.push({ seg: text.slice(cursor), hit: false })
  return out
}

function openHit(path: string, line: number): void {
  docs.openAndReveal(path, line)
}

/** folderPicked 仅在本次对话框发起期间接受（广播消息，防与设置面板等串扰） */
let picking = false

function browse(): void {
  if (searching.value || picking) return
  picking = true
  sendPickFolder()
}

function toggleReplace(): void {
  replaceOpen.value = !replaceOpen.value
  if (replaceOpen.value) {
    void nextTick(() => replaceEl.value?.focus())
  }
}

function close(): void {
  invalidatePreview()
  ui.searchFilesVisible = false
}

function handleMsg(msg: HostMessage): void {
  if (msg.t === 'searchInFilesResult' && msg.log !== undefined) return
  switch (msg.t) {
    case 'searchInFilesResult':
      if (pendingSearch === null || msg.previewId !== pendingSearch) return
      pendingSearch = null
      searching.value = false
      if (msg.error !== undefined) {
        void alertBox(tf('sif.fail', msg.error), { kind: 'error' })
        return
      }
      results.value = msg.results
      truncated.value = msg.truncated
      scanned.value = msg.scanned
      skipped.value = msg.skipped
      searched.value = true
      if (!msg.truncated && msg.results.length > 0 && msg.results.every(f => f.occurrences !== undefined)) {
        previewId.value = msg.previewId
      }
      break
    case 'replaceInFilesResult':
      if (pendingReplace === null || msg.previewId !== pendingReplace) return
      pendingReplace = null
      replacing.value = false
      if (msg.error !== undefined) {
        void alertBox(tf('sif.replaceFail', msg.error), { kind: 'error' })
        return
      }
      if (msg.errors.length > 0) {
        void alertBox(tf('sif.partialFail', msg.errors.join('\n')), { kind: 'error' })
      } else {
        void alertBox(tf('sif.done', msg.files, msg.replacements), { kind: 'success' })
      }
      runSearch() // 替换后自动刷新结果
      break
    case 'folderPicked':
      // null = 用户取消；仅接受自己发起的对话框回包
      if (picking) {
        picking = false
        if (msg.path !== null && !searching.value) {
          root.value = msg.path
          if (searchAfterPick) runSearch()
        }
        searchAfterPick = false
      }
      break
  }
}

function onPanelKeydown(ev: KeyboardEvent): void {
  const t = ev.target
  // 原生 renderer 的假 DOM 无 HTMLElement 基类（instanceof 恒 false），
  // 用 tagName 判定即可。
  if (ev.key === 'Enter' && t !== null && (t as HTMLElement).tagName === 'INPUT') {
    ev.preventDefault()
    runSearch()
  }
}

function onWindowKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape' && !ev.defaultPrevented && !ui.settingsOpen && ui.searchFilesVisible) {
    ev.preventDefault()
    close()
  }
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown)
  offHost = onHostMessage(handleMsg)
  // v-if 挂载时 visible 已是 true、焦点 tick 早已递增——两个 watcher 都不会再
  // 触发，必须挂载后主动补齐默认目录并聚焦一次（原生 renderer 靠这一步拿到 caret）。
  if (ui.searchFilesVisible) {
    if (root.value === '') root.value = defaultRoot()
    focusPattern()
  }
})
onBeforeUnmount(() => {
  invalidatePreview()
  window.removeEventListener('keydown', onWindowKeydown)
  offHost?.()
  offHost = null
})
</script>

<template>
  <!-- role=dialog：原生命中测试把卡片空白区判为 Blocked，点击不会穿透到编辑器 -->
  <div ref="rootEl" class="sif-panel" role="dialog" :aria-label="t('sif.title')" @keydown="onPanelKeydown">
    <!-- 查找主行：单条内嵌图标的搜索栏（紧凑浮层，图标与输入同一视觉面） -->
    <div class="sif-bar">
      <span class="sif-glass" aria-hidden="true">
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round">
          <circle cx="6.8" cy="6.8" r="4.3" />
          <path d="m10.2 10.2 3 3" />
        </svg>
      </span>
      <input
        ref="patternEl"
        v-model="pattern"
        type="text"
        class="sif-pattern"
        :placeholder="t('sif.patternPlaceholder')"
        :aria-label="t('sif.find')"
        spellcheck="false"
      />
      <span v-if="counterText !== ''" class="sif-count" :title="statusText">{{ counterText }}</span>
      <button type="button" class="sif-tog" :class="{ on: caseSensitive }" :title="t('find.caseTitle')" @click="caseSensitive = !caseSensitive">
        Aa
      </button>
      <button type="button" class="sif-tog sif-tog-word" :class="{ on: wholeWord }" :title="t('rule.wholeWord')" @click="wholeWord = !wholeWord">
        {{ t('sif.wholeWord') }}
      </button>
      <span class="sif-divider" aria-hidden="true"></span>
      <button
        type="button"
        class="sif-ibtn sif-replace-toggle"
        :class="{ on: replaceOpen }"
        :title="t('sif.toggleReplace')"
        :aria-label="t('sif.toggleReplace')"
        :aria-expanded="replaceOpen ? 'true' : 'false'"
        @click="toggleReplace"
      >
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round">
          <path d="M3.5 5.5h7.5" />
          <path d="M9 3.5 11 5.5 9 7.5" />
          <path d="M12.5 10.5H5" />
          <path d="M7 8.5 5 10.5 7 12.5" />
        </svg>
      </button>
      <AppButton
        size="small"
        type="primary"
        :dashed="!canSearch"
        :disabled="!canSearch || searching || replacing || confirming"
        :title="t('sif.searchAll')"
        @click="runSearch"
      >
        {{ searching ? t('sif.searchingShort') : t('sif.searchShort') }}
      </AppButton>
      <button
        type="button"
        class="sif-close"
        :title="t('find.close')"
        :aria-label="t('find.close')"
        @click="close"
      >
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
          <path d="m4 4 8 8" />
          <path d="m12 4-8 8" />
        </svg>
      </button>
    </div>
    <!-- 渐进披露：替换行由交换图标唤出，默认完全不可见 -->
    <div v-if="replaceOpen" class="sif-bar sif-replace-row">
      <span class="sif-glass" aria-hidden="true">
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round">
          <path d="M3.5 5.5h7.5" />
          <path d="M9 3.5 11 5.5 9 7.5" />
          <path d="M12.5 10.5H5" />
          <path d="M7 8.5 5 10.5 7 12.5" />
        </svg>
      </span>
      <input
        ref="replaceEl"
        v-model="replacement"
        type="text"
        class="sif-replace"
        :placeholder="t('sif.replacePlaceholder')"
        :aria-label="t('sif.replace')"
        spellcheck="false"
      />
      <AppButton
        size="small"
        type="primary"
        :dashed="!canReplace"
        :disabled="!canReplace"
        :title="t(previewId === null ? 'sif.searchAll' : 'sif.replaceHint')"
        @click="runReplace"
      >
        {{ replacing ? t('sif.replacingShort') : t('sif.replaceShort') }}
      </AppButton>
    </div>
    <!-- 范围行：默认只露目录 chip；展开后才出现目录/过滤编辑 -->
    <div class="sif-scope">
      <button
        type="button"
        class="sif-scope-chip"
        :class="{ on: scopeOpen }"
        :title="scopeTitle"
        :aria-expanded="scopeOpen ? 'true' : 'false'"
        @click="scopeOpen = !scopeOpen"
      >
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round">
          <path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h2.6l1.4 1.6h5.6A1.2 1.2 0 0 1 14 5.8v6A1.2 1.2 0 0 1 12.8 13H3.2A1.2 1.2 0 0 1 2 11.8Z" />
        </svg>
        <span class="sif-scope-name">{{ scopeLabel }}</span>
        <svg class="sif-scope-caret" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round">
          <path d="m4.5 6.5 3.5 3.5 3.5-3.5" />
        </svg>
      </button>
      <span v-if="!scopeOpen && filters.trim() !== ''" class="sif-filter-chip" :title="t('sif.filterTitle')">{{ filters.trim() }}</span>
      <span class="sif-status" :title="statusText">{{ statusText }}</span>
    </div>
    <div v-if="scopeOpen" class="sif-scope-edit">
      <div class="sif-subfield sif-subfield-dir">
        <span class="sif-sublead">{{ t('sif.dir') }}</span>
        <input
          v-model="root"
          type="text"
          class="sif-root"
          :placeholder="t('sif.dirPlaceholder')"
          :aria-label="t('sif.dir')"
          spellcheck="false"
        />
        <AppButton size="tiny" :disabled="searching" @click="browse">{{ t('common.browse') }}</AppButton>
      </div>
      <div class="sif-subfield">
        <span class="sif-sublead">{{ t('sif.filter') }}</span>
        <input
          v-model="filters"
          type="text"
          class="sif-filters"
          :placeholder="t('sif.filterPlaceholder')"
          :title="t('sif.filterTitle')"
          :aria-label="t('sif.filter')"
          spellcheck="false"
        />
      </div>
    </div>
    <div v-if="searched && !searching && results.length === 0" class="sif-empty">{{ t('sif.noResults') }}</div>
    <div v-if="results.length > 0" class="sif-results">
      <div v-for="f in results" :key="f.path" class="sif-file">
        <div class="sif-file-head" :title="f.path">
          <span class="sif-file-name">{{ basename(f.path) }}</span>
          <span v-if="relDir(f.path) !== ''" class="sif-file-dir">{{ relDir(f.path) }}</span>
          <span class="sif-file-count">{{ tf('sif.fileCount', f.occurrences ?? f.hits.length) }}</span>
        </div>
        <div
          v-for="h in f.hits"
          :key="h.line"
          class="sif-hit"
          @click="openHit(f.path, h.line)"
        >
          <span class="sif-line">{{ h.line }}</span>
          <span class="sif-text"><template v-for="(seg, i) in highlight(h.text)" :key="i"><mark v-if="seg.hit">{{ seg.seg }}</mark><template v-else>{{ seg.seg }}</template></template></span>
        </div>
      </div>
    </div>
  </div>
</template>
