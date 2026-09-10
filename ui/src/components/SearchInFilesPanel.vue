<script setup lang="ts">
/** 跨文件查找/替换面板（P4 Find in Files，N++ 对齐）：
 * 单模式串 + 大小写/整词选项 + 通配过滤器（如 *.md;*.txt，空 = 全部）；
 * 宿主递归扫描（searchInFiles → searchInFilesResult），结果按文件分组、
 * 命中行预览（pattern 段高亮），点击行 = 打开文件并定位（docs.openAndReveal，
 * 大文件自动走只读窗口）；替换前置确认，宿主逐文件留底备份（崩溃恢复目录）。
 * 目录来源：工作区根 / 当前文件目录 / 浏览按钮（pickFolder）。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  onHostMessage,
  sendPickFolder,
  sendReplaceInFiles,
  sendSearchInFiles,
} from '../bridge/client'
import type { HostMessage } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'
import { basename, useDocuments } from '../stores/documents'
import { useUi } from '../stores/ui'

interface Hit {
  line: number
  text: string
}
interface FileResult {
  path: string
  hits: Hit[]
}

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
const results = ref<FileResult[]>([])
const truncated = ref(false)
const scanned = ref(0)
const skipped = ref(0)

const rootEl = ref<HTMLElement | null>(null)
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
    if (!visible) return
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
  rootEl.value?.querySelector<HTMLInputElement>('input.sif-pattern')?.focus()
}

function parseFilters(): string[] {
  return filters.value
    .split(/[;；]/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}

const canSearch = computed(() => root.value.trim() !== '' && pattern.value !== '')

function runSearch(): void {
  if (!canSearch.value || searching.value) return
  searching.value = true
  results.value = []
  sendSearchInFiles(root.value.trim(), pattern.value, caseSensitive.value, wholeWord.value, parseFilters())
}

async function runReplace(): Promise<void> {
  if (!canSearch.value || replacing.value) return
  const n = totalHits.value
  const f = results.value.length
  const msg = n > 0
    ? tf('sif.confirm', f, n, pattern.value, replacement.value)
    : tf('sif.confirmNoPreview', root.value.trim(), pattern.value)
  if (!(await confirmBox(msg, { kind: 'warn', confirmLabel: t('common.continue') }))) return
  replacing.value = true
  sendReplaceInFiles(
    root.value.trim(),
    pattern.value,
    replacement.value,
    caseSensitive.value,
    wholeWord.value,
    parseFilters(),
  )
}

const totalHits = computed(() => results.value.reduce((acc, f) => acc + f.hits.length, 0))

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

function close(): void {
  ui.searchFilesVisible = false
}

function handleMsg(msg: HostMessage): void {
  switch (msg.t) {
    case 'searchInFilesResult':
      searching.value = false
      if (msg.error !== undefined) {
        void alertBox(tf('sif.fail', msg.error), { kind: 'error' })
        return
      }
      results.value = msg.results
      truncated.value = msg.truncated
      scanned.value = msg.scanned
      skipped.value = msg.skipped
      break
    case 'replaceInFilesResult':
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
        if (msg.path !== null && !searching.value) root.value = msg.path
      }
      break
  }
}

function onPanelKeydown(ev: KeyboardEvent): void {
  const t = ev.target
  if (ev.key === 'Enter' && t instanceof HTMLElement && t.tagName === 'INPUT') {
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
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown)
  offHost?.()
  offHost = null
})
</script>

<template>
  <div ref="rootEl" class="sif-panel" @keydown="onPanelKeydown">
    <div class="sif-form">
      <span class="sif-lead">{{ t('sif.dir') }}</span>
      <input
        v-model="root"
        type="text"
        class="sif-root"
        :placeholder="t('sif.dirPlaceholder')"
        spellcheck="false"
      />
      <button type="button" class="btn" :disabled="searching" @click="browse">{{ t('common.browse') }}</button>
      <span class="sif-lead">{{ t('sif.filter') }}</span>
      <input
        v-model="filters"
        type="text"
        class="sif-filters"
        :placeholder="t('sif.filterPlaceholder')"
        spellcheck="false"
        :title="t('sif.filterTitle')"
      />
    </div>
    <div class="sif-form">
      <span class="sif-lead">{{ t('sif.find') }}</span>
      <input
        v-model="pattern"
        type="text"
        class="sif-pattern"
        :placeholder="t('sif.patternPlaceholder')"
        spellcheck="false"
      />
      <button type="button" class="btn" :class="{ on: caseSensitive }" :title="t('find.caseTitle')" @click="caseSensitive = !caseSensitive">
        Aa
      </button>
      <button type="button" class="btn" :class="{ on: wholeWord }" :title="t('rule.wholeWord')" @click="wholeWord = !wholeWord">
        {{ t('sif.wholeWord') }}
      </button>
      <span class="sif-lead">{{ t('sif.replace') }}</span>
      <input
        v-model="replacement"
        type="text"
        class="sif-replace"
        :placeholder="t('sif.replacePlaceholder')"
        spellcheck="false"
      />
      <button type="button" class="btn" :disabled="!canSearch || searching" @click="runSearch">
        {{ searching ? t('sif.searching') : t('sif.searchAll') }}
      </button>
      <button
        type="button"
        class="btn primary"
        :disabled="!canSearch || replacing"
        @click="runReplace"
      >
        {{ replacing ? t('sif.replacing') : t('sif.replaceAll') }}
      </button>
      <button type="button" class="btn" @click="close">{{ t('find.close') }}</button>
    </div>
    <div v-if="statusText !== ''" class="sif-status">{{ statusText }}</div>
    <div v-if="results.length > 0" class="sif-results">
      <div v-for="f in results" :key="f.path" class="sif-file">
        <div class="sif-file-head" :title="f.path">
          <span class="sif-file-name">{{ basename(f.path) }}</span>
          <span class="sif-file-count">{{ tf('sif.fileCount', f.hits.length) }}</span>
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
