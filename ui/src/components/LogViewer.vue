<script lang="ts">
let nextLogView = 0
let nextLogRequest = 0
</script>

<script setup lang="ts">
/** 独立日志视图：只持有来源选择、窗口及交互状态，文件索引/拼接/查找在 Rust。
 * 所有回包按视图与请求身份隔离；尾部回包不能覆盖手动阅读或编辑器 model。 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { AppButton } from 'crabpad-ui'
import { onHostMessage, sendLogCancel, sendLogPick, sendLogSearch, sendLogWindow } from '../bridge/client'
import type { HostMessage, LogRow, LogSourceInfo, LogViewRequest } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { basename } from '../stores/documents'
import { cjkFamilyCss, useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'
import { msgState } from '../msgbox'

const props = defineProps<{ path: string }>()
const ui = useUi()
const settings = useSettings()
const viewId = ++nextLogView
const pageSize = 500
const body = ref<HTMLElement | null>(null)
const horizontalLeft = ref(0)
const horizontalMax = ref(0)
const searchInput = ref<HTMLInputElement | null>(null)
const sourcesOpen = ref(false)
const showFileNames = ref(false)
const readingKey = ref<string | null>(null)
const textRevision = ref(0)
const sources = ref<LogSourceInfo[]>([])
const rows = ref<LogRow[]>([])
const searchRows = ref<LogRow[]>([])
const startLine = ref(1)
const totalLines = ref(0)
const error = ref('')
const pattern = ref('')
const caseSensitive = ref(false)
const wholeWord = ref(false)
const regularExpression = ref(false)
const searchMode = ref(false)
const searching = ref(false)
const resultOffset = ref(0)
const truncated = ref(false)
const scanned = ref(0)
const sampled = ref(false)
const follow = ref<'off' | 'following' | 'paused'>('off')
const loading = ref(false)
const picking = ref(false)
const focused = ref<{ path: string; line: number } | null>(null)
let pendingWindow: { id: number; action: NonNullable<LogViewRequest['action']>; incremental: boolean } | null = null
let pendingSearch: number | null = null
let pendingPick: number | null = null
let followTimer: number | undefined
let offHost: (() => void) | undefined
let disposed = false
let programmaticUntil = 0
let scrollFrame: number | undefined
let scrollGeneration = 0
let viewportFrame: number | undefined
let viewportObserver: ResizeObserver | undefined
let previousScrollTop = 0
let previousViewportWidth = 0
const rowElements = new Map<string, HTMLElement>()

function rowKey(row: { path: string; line: number }): string { return `${row.path}:${row.line}` }

function setRowElement(row: LogRow, element: unknown): void {
  if (element) rowElements.set(rowKey(row), element as HTMLElement)
  else rowElements.delete(rowKey(row))
}

function cancelScroll(): void {
  scrollGeneration++
  if (scrollFrame !== undefined) window.cancelAnimationFrame(scrollFrame)
  scrollFrame = undefined
}

const visibleRows = computed(() => searchMode.value ? searchRows.value.slice(resultOffset.value, resultOffset.value + pageSize) : rows.value)
const readingRow = computed(() => visibleRows.value.find(row => rowKey(row) === readingKey.value) ?? visibleRows.value[0])
const sourceErrors = computed(() => sources.value.filter(source => source.error !== undefined))
const followLabel = computed(() => t(follow.value === 'following' ? 'log.following' : follow.value === 'paused' ? 'log.resume' : 'log.follow'))
const range = computed(() => searchMode.value
  ? tf('log.matches', searchRows.value.length, scanned.value)
  : sampled.value ? tf('log.sampled', rows.value.length, totalLines.value)
  : tf('sb.range', rows.value[0]?.globalLine ?? startLine.value, rows.value.at(-1)?.globalLine ?? startLine.value, totalLines.value))
const lineStyle = computed(() => ({ fontFamily: `${settings.fontFamily}, ${cjkFamilyCss(settings.editor.cjkFontFamily)}, monospace`, fontSize: `${settings.fontSize}px`,
  lineHeight: `${Math.round(settings.fontSize * settings.lineHeight)}px` }))

function clearFollowTimer(): void {
  if (followTimer !== undefined) window.clearTimeout(followTimer)
  followTimer = undefined
}

function cancelWindow(): void {
  cancelScroll()
  if (pendingWindow !== null) sendLogCancel(pendingWindow.id)
  pendingWindow = null
  loading.value = false
}

function pauseFollow(): void {
  cancelScroll()
  clearFollowTimer()
  if (follow.value === 'following') follow.value = 'paused'
  if (pendingWindow?.action === 'tail') cancelWindow()
}

function scheduleFollow(): void {
  clearFollowTimer()
  if (disposed || follow.value !== 'following') return
  followTimer = window.setTimeout(() => {
    followTimer = undefined
    if (disposed || follow.value !== 'following') return
    if (pendingWindow === null && pendingSearch === null && pendingPick === null) requestWindow('tail', 1, undefined, 'selected', true)
    else scheduleFollow()
  }, 1500)
}

function requestWindow(action: NonNullable<LogViewRequest['action']> = 'window', start = startLine.value,
  anchor?: LogViewRequest['anchor'], order: LogViewRequest['order'] = 'selected', incremental = false): void {
  if (disposed || ui.logPaths.length === 0) return
  cancelWindow()
  const id = ++nextLogRequest
  pendingWindow = { id, action, incremental }
  loading.value = true
  error.value = ''
  sendLogWindow({ viewId, requestId: id, paths: action === 'discover' ? [props.path] : [...ui.logPaths], action, order, anchor,
    ...(incremental ? { after: sources.value.map(source => ({ path: source.path, totalLines: source.totalLines, version: source.version })) } : {}) }, start, pageSize)
}

function stopSearch(): void {
  if (pendingSearch !== null) sendLogCancel(pendingSearch)
  pendingSearch = null
  searching.value = false
}

function browse(): void {
  stopSearch()
  searchMode.value = false
}

function goTop(): void {
  focused.value = null
  pauseFollow()
  if (searchMode.value) { resultOffset.value = 0; scrollTo(false); return }
  requestWindow('window', 1)
}

function goBottom(): void {
  focused.value = null
  if (searchMode.value) {
    resultOffset.value = Math.max(0, searchRows.value.length - pageSize)
    scrollTo(true)
    return
  }
  if (follow.value === 'paused') follow.value = 'following'
  requestWindow('tail')
}

function firstVisibleRow(): LogRow | undefined {
  const viewport = body.value?.getBoundingClientRect()
  if (!viewport || viewport.height <= 0) return undefined
  return visibleRows.value.find(row => {
    const rect = rowElements.get(rowKey(row))?.getBoundingClientRect()
    return rect && rect.height > 0 && rect.bottom > viewport.top && rect.top < viewport.bottom
  })
}

function page(direction: -1 | 1): void {
  focused.value = null
  pauseFollow()
  const element = body.value
  const height = element?.clientHeight ?? 0
  const max = element ? Math.max(0, element.scrollHeight - height) : 0
  if (element && height > 0 && (direction < 0 ? element.scrollTop > 0 : element.scrollTop < max - 1)) {
    element.scrollTop = Math.max(0, Math.min(max, element.scrollTop + direction * height * 0.8))
    return
  }
  const anchor = firstVisibleRow() ?? visibleRows.value[0]
  const visibleIndex = anchor ? visibleRows.value.indexOf(anchor) : 0
  const rowHeight = anchor ? rowElements.get(rowKey(anchor))?.getBoundingClientRect().height : 0
  const step = Math.max(1, height > 0
    ? Math.floor(height * 0.8 / (rowHeight || Math.max(22, Math.round(settings.fontSize * settings.lineHeight))))
    : Math.floor((visibleRows.value.length || pageSize) * 0.8))
  if (searchMode.value) {
    const target = Math.max(0, Math.min(searchRows.value.length - 1, resultOffset.value + visibleIndex + direction * step))
    resultOffset.value = Math.max(0, Math.min(Math.max(0, searchRows.value.length - pageSize), target - Math.floor(pageSize / 2)))
    scrollTo(false, searchRows.value[target]?.globalLine)
    return
  }
  const edge = direction < 0 ? rows.value[0] : rows.value.at(-1)
  if (edge && (direction < 0 ? edge.globalLine === 1 : edge.globalLine >= totalLines.value)) {
    scrollTo(direction > 0)
    return
  }
  if (anchor) requestWindow('window', 1, { path: anchor.path, line: anchor.line, offset: direction * step })
}

function toggleFollow(): void {
  browse()
  if (follow.value === 'following') {
    follow.value = 'off'
    clearFollowTimer()
    if (pendingWindow?.action === 'tail') cancelWindow()
  } else {
    follow.value = 'following'
    requestWindow('tail')
  }
}

function scrollTo(bottom: boolean, anchorLine?: number): void {
  cancelScroll()
  const generation = scrollGeneration
  programmaticUntil = Date.now() + 150
  void nextTick(() => {
    if (disposed || generation !== scrollGeneration || !body.value) return
    // 新内容尚未回传高度；由宿主在本帧布局后钳制到底，不使用旧 scrollHeight。
    body.value.scrollTop = bottom ? Number.MAX_SAFE_INTEGER : 0
    if (bottom) return
    const target = anchorLine === undefined ? focused.value : visibleRows.value.find(row => row.globalLine === anchorLine)
    if (!target) return
    const key = rowKey(target), center = focused.value !== null
    let attempts = 0
    const reveal = (): void => {
      scrollFrame = undefined
      if (disposed || generation !== scrollGeneration || !body.value) return
      const row = rowElements.get(key)
      const root = body.value.getBoundingClientRect()
      const rect = row?.getBoundingClientRect()
      if (rect && rect.height > 0 && root.height > 0) {
        programmaticUntil = Date.now() + 150
        body.value.scrollTop = Math.max(0, body.value.scrollTop + rect.top - root.top
          - (center ? Math.max(0, (root.height - rect.height) / 2) : 0))
      }
      if (++attempts < 2) scrollFrame = window.requestAnimationFrame(reveal)
    }
    scrollFrame = window.requestAnimationFrame(reveal)
  })
}

function realignViewport(anchor: LogRow | undefined): void {
  if (follow.value === 'following') scrollTo(true)
  else if (anchor) scrollTo(false, anchor.globalLine)
}

function toggleFileNames(): void {
  const anchor = firstVisibleRow()
  showFileNames.value = !showFileNames.value
  if (settings.editor.wordWrap) realignViewport(anchor)
  scheduleViewportSync()
}

function syncViewport(): void {
  const element = body.value
  if (!element) return
  const width = element.clientWidth
  const resized = previousViewportWidth > 0 && width > 0 && previousViewportWidth !== width
  previousViewportWidth = width
  if (resized && settings.editor.wordWrap) realignViewport(readingRow.value)
  const first = firstVisibleRow()
  readingKey.value = first ? rowKey(first) : null
  horizontalLeft.value = element.scrollLeft
  horizontalMax.value = Math.max(0, Math.ceil(element.scrollWidth - width))
}

function scheduleViewportSync(): void {
  if (disposed || viewportFrame !== undefined) return
  viewportFrame = window.requestAnimationFrame(() => {
    viewportFrame = undefined
    if (!disposed) syncViewport()
  })
}

function onHorizontalInput(event: Event): void {
  const left = Number((event.target as HTMLInputElement).value)
  if (body.value && !settings.editor.wordWrap && Number.isFinite(left)) body.value.scrollLeft = left
}

function onScroll(): void {
  const element = body.value
  if (!element) return
  const vertical = previousScrollTop !== element.scrollTop
  previousScrollTop = element.scrollTop
  syncViewport()
  if (vertical && follow.value === 'following' && Date.now() >= programmaticUntil
    && element.scrollTop < element.scrollHeight - element.clientHeight - 2) pauseFollow()
}

function onWheel(event: WheelEvent): void {
  cancelScroll()
  if (event.deltaY < 0) pauseFollow()
}

function addPaths(paths: string[]): void {
  const selected = [...new Set([...ui.logPaths, ...paths])]
  if (selected.length > 128) { error.value = t('log.limit'); return }
  ui.logPaths = selected
  browse()
  pauseFollow()
  requestWindow('window', 1)
}

function pickFiles(): void {
  if (pendingPick !== null) return
  pauseFollow()
  pendingPick = ++nextLogRequest
  picking.value = true
  sendLogPick(viewId, pendingPick)
}

function discoverFiles(): void {
  pauseFollow()
  browse()
  requestWindow('discover', 1)
}

function changeOrder(order: 'name' | 'modified'): void {
  pauseFollow()
  browse()
  requestWindow('window', 1, undefined, order)
}

function moveSource(index: number, direction: -1 | 1): void {
  const next = index + direction
  if (next < 0 || next >= ui.logPaths.length) return
  const paths = [...ui.logPaths]
  const [path] = paths.splice(index, 1)
  paths.splice(next, 0, path)
  ui.logPaths = paths
  pauseFollow(); browse(); requestWindow('window', 1)
}

function removeSource(path: string): void {
  if (ui.logPaths.length <= 1) return
  ui.logPaths = ui.logPaths.filter(value => value !== path)
  pauseFollow(); browse(); requestWindow('window', 1)
}

function runSearch(): void {
  if (pattern.value === '' || ui.logPaths.length === 0) return
  pauseFollow()
  cancelWindow()
  stopSearch()
  pendingSearch = ++nextLogRequest
  searchRows.value = []
  searchMode.value = true
  searching.value = true
  resultOffset.value = 0
  truncated.value = false
  scanned.value = 0
  error.value = ''
  sendLogSearch({ viewId, requestId: pendingSearch, paths: [...ui.logPaths], regularExpression: regularExpression.value },
    pattern.value, caseSensitive.value, wholeWord.value)
}

function jumpToRow(row: LogRow): void {
  pauseFollow()
  browse()
  focused.value = { path: row.path, line: row.line }
  requestWindow('window', 1, focused.value)
}

function handleHost(msg: HostMessage): void {
  if (disposed || (msg.t !== 'linesRead' && msg.t !== 'searchInFilesResult')) return
  const log = msg.log
  if (!log || log.viewId !== viewId) return
  if (msg.t === 'searchInFilesResult') {
    if (log.requestId !== pendingSearch) return
    if (log.error) error.value = log.error
    sources.value = log.sources
    searchRows.value.push(...log.rows)
    scanned.value = msg.scanned
    truncated.value = msg.truncated
    searching.value = !log.done
    if (log.done) pendingSearch = null
    return
  }
  if (log.requestId === pendingPick) {
    pendingPick = null
    picking.value = false
    if (log.error) error.value = log.error
    else if (log.sources.length > 0) addPaths(log.sources.map(source => source.path))
    return
  }
  if (log.requestId !== pendingWindow?.id) return
  const { action, incremental } = pendingWindow
  pendingWindow = null
  loading.value = false
  if (log.error) { error.value = log.error; pauseFollow(); return }
  if (action === 'discover') { addPaths(log.sources.map(source => source.path)); return }
  const updates = new Map(log.rows.map(row => [rowKey(row), row]))
  const byPath = new Map(log.sources.map(source => [source.path, source]))
  const reset = new Set(log.resetPaths ?? [])
  const retained = rows.value.flatMap(row => {
    const source = byPath.get(row.path)
    if (source === undefined || source.error !== undefined || row.line > source.totalLines || reset.has(row.path)) return []
    return [{ ...row, globalLine: source.startLine + row.line - 1 }]
  })
  const previousKeys = new Set(retained.map(rowKey))
  const nextRows = incremental
    ? [...retained.map(row => updates.get(rowKey(row)) ?? row), ...log.rows.filter(row => !previousKeys.has(rowKey(row)))].slice(-pageSize)
    : log.rows
  // 主动到底必须回到末行；只有无变化的增量跟踪可以跳过滚动。
  const reposition = !incremental || JSON.stringify(sources.value) !== JSON.stringify(log.sources) || JSON.stringify(rows.value) !== JSON.stringify(nextRows)
  sources.value = log.sources
  ui.logPaths = log.sources.map(source => source.path)
  sampled.value = incremental
  if (!incremental || log.rows.length > 0) startLine.value = msg.startLine
  totalLines.value = msg.totalLines
  truncated.value = log.truncated ?? false
  if (reposition) {
    rows.value = nextRows
    scrollTo(action === 'tail', log.anchorLine)
  }
  if (sourceErrors.value.length > 0 && follow.value === 'following') pauseFollow()
  scheduleFollow()
}

function onKey(event: KeyboardEvent): void {
  if (event.defaultPrevented || ui.settingsOpen || msgState.current !== null) return
  const tag = (event.target as HTMLElement | null)?.tagName
  if (tag === 'INPUT' || tag === 'TEXTAREA') return
  const action = event.key === 'PageUp' ? () => page(-1) : event.key === 'PageDown' ? () => page(1)
    : event.key === 'Home' ? goTop : event.key === 'End' ? goBottom
    : event.shiftKey && !event.ctrlKey && !event.altKey && event.key.toLowerCase() === 'f' ? toggleFollow : null
  if (action) { event.preventDefault(); event.stopPropagation(); action() }
}

watch([pattern, caseSensitive, wholeWord, regularExpression], () => { stopSearch(); searchMode.value = false }, { flush: 'sync' })
watch(() => ui.logSearchFocusTick, () => { void nextTick(() => searchInput.value?.focus()) })
watch(visibleRows, () => { textRevision.value++; scheduleViewportSync() }, { flush: 'post' })
watch(lineStyle, scheduleViewportSync, { flush: 'post' })
watch(() => settings.editor.wordWrap, wrap => {
  const anchor = firstVisibleRow()
  if (wrap && body.value) body.value.scrollLeft = 0
  realignViewport(anchor)
  scheduleViewportSync()
})

onMounted(() => {
  if (!ui.logPaths.includes(props.path)) ui.logPaths = [...ui.logPaths, props.path]
  offHost = onHostMessage(handleHost)
  window.addEventListener('keydown', onKey)
  if (body.value) {
    viewportObserver = new ResizeObserver(syncViewport)
    viewportObserver.observe(body.value)
  }
  scheduleViewportSync()
  requestWindow('window', 1)
})

onBeforeUnmount(() => {
  disposed = true
  viewportObserver?.disconnect()
  if (viewportFrame !== undefined) window.cancelAnimationFrame(viewportFrame)
  clearFollowTimer()
  stopSearch()
  cancelWindow()
  offHost?.()
  rowElements.clear()
  window.removeEventListener('keydown', onKey)
  sendLogWindow({ viewId, requestId: ++nextLogRequest, paths: [], action: 'close' })
})
</script>

<template>
  <section class="log-viewer" :aria-label="t('log.title')">
    <div class="log-toolbar">
      <span class="log-title">{{ t('log.title') }}</span>
      <AppButton class="log-top" size="tiny" @click="goTop">{{ t('log.top') }}</AppButton>
      <AppButton class="log-page-up" size="tiny" @click="page(-1)">{{ t('log.pageUp') }}</AppButton>
      <AppButton class="log-page-down" size="tiny" @click="page(1)">{{ t('log.pageDown') }}</AppButton>
      <AppButton class="log-bottom" size="tiny" @click="goBottom">{{ t('log.bottom') }}</AppButton>
      <AppButton class="log-follow" size="tiny" :type="follow === 'following' ? 'primary' : 'default'" @click="toggleFollow">{{ followLabel }}</AppButton>
      <AppButton class="log-sources-toggle" size="tiny" @click="sourcesOpen = !sourcesOpen">{{ tf('log.sources', ui.logPaths.length) }}</AppButton>
      <AppButton class="log-file-names" size="tiny" :type="showFileNames ? 'primary' : 'default'" @click="toggleFileNames">{{ t(showFileNames ? 'log.hideFileNames' : 'log.showFileNames') }}</AppButton>
      <AppButton size="tiny" @click="pauseFollow(); browse(); requestWindow()">{{ t('log.refresh') }}</AppButton>
      <AppButton class="log-exit" size="tiny" @click="ui.togglePreview()">{{ t('log.edit') }}</AppButton>
    </div>
    <div class="log-searchbar">
      <input ref="searchInput" v-model="pattern" class="log-search-input" :placeholder="t('log.searchPlaceholder')" @keydown.enter.prevent="runSearch" />
      <AppButton size="tiny" :type="caseSensitive ? 'primary' : 'default'" @click="caseSensitive = !caseSensitive" :title="t('find.caseSensitive')">Aa</AppButton>
      <AppButton size="tiny" :type="wholeWord ? 'primary' : 'default'" @click="wholeWord = !wholeWord">{{ t('log.wholeWord') }}</AppButton>
      <AppButton size="tiny" :type="regularExpression ? 'primary' : 'default'" @click="regularExpression = !regularExpression">.*</AppButton>
      <AppButton class="log-search-go" size="tiny" type="primary" :disabled="pattern === ''" @click="runSearch">{{ t('log.search') }}</AppButton>
      <AppButton v-if="searching" size="tiny" @click="stopSearch">{{ t('log.stop') }}</AppButton>
      <AppButton v-if="searchMode" size="tiny" @click="browse">{{ t('log.browse') }}</AppButton>
    </div>
    <div v-if="sourcesOpen" class="log-source-panel">
      <div class="log-source-actions">
        <AppButton class="log-add-files" size="tiny" :disabled="picking" @click="pickFiles">{{ t('log.addFiles') }}</AppButton>
        <AppButton class="log-discover" size="tiny" @click="discoverFiles">{{ t('log.discover') }}</AppButton>
        <AppButton size="tiny" @click="changeOrder('name')">{{ t('log.sortName') }}</AppButton>
        <AppButton size="tiny" @click="changeOrder('modified')">{{ t('log.sortTime') }}</AppButton>
      </div>
      <div class="log-source-list">
        <div v-for="(path, index) in ui.logPaths" :key="path" class="log-source">
          <span class="log-source-path" :title="path">{{ path }}</span>
          <AppButton size="tiny" :disabled="index === 0" @click="moveSource(index, -1)">↑</AppButton>
          <AppButton size="tiny" :disabled="index === ui.logPaths.length - 1" @click="moveSource(index, 1)">↓</AppButton>
          <AppButton size="tiny" :disabled="ui.logPaths.length <= 1" @click="removeSource(path)">×</AppButton>
        </div>
      </div>
    </div>
    <div class="log-status" role="status">
      <span>{{ loading ? t('common.loading') : range }}</span>
      <span v-if="readingRow" class="log-current-line">{{ tf('log.currentLine', readingRow.globalLine) }}</span>
      <span v-if="searching">{{ t('log.searching') }}</span>
      <span v-if="follow === 'paused'">{{ t('log.paused') }}</span>
      <span v-if="truncated">{{ t('log.truncated') }}</span>
    </div>
    <div v-if="error || sourceErrors.length" class="log-errors">
      <div v-if="error" class="log-error" role="alert">{{ error }}</div>
      <div v-for="source in sourceErrors" :key="source.path" class="log-error" role="alert">{{ source.path }}: {{ source.error }}</div>
    </div>
    <div ref="body" class="log-rows" :class="{ 'log-wrap': settings.editor.wordWrap, 'log-with-file-names': showFileNames }"
      :data-log-text-revision="textRevision" :style="lineStyle" @scroll="onScroll" @wheel="onWheel" @mousedown="pauseFollow">
      <div v-for="row in visibleRows" :key="rowKey(row)" :ref="element => setRowElement(row, element)" class="log-row" :data-global-line="row.globalLine"
        :class="{ 'log-row-focused': focused?.path === row.path && focused.line === row.line, 'log-current-row': readingRow?.globalLine === row.globalLine }">
        <button class="log-origin" :title="`${row.path}:${row.line}`" @click="jumpToRow(row)">{{ showFileNames ? `#${ui.logPaths.indexOf(row.path) + 1} ${basename(row.path)}:${row.line}` : row.globalLine }}</button>
        <div class="log-content">
          <pre class="log-text">{{ row.text }}</pre>
          <span v-if="row.truncated" class="log-clipped">{{ t('log.lineTruncated') }}</span>
        </div>
      </div>
      <span v-if="!loading && visibleRows.length === 0" class="log-empty">{{ t(searchMode ? 'log.noMatches' : 'log.empty') }}</span>
    </div>
    <input v-if="!settings.editor.wordWrap && horizontalMax > 0" class="log-horizontal" type="range" min="0"
      :max="horizontalMax" :value="horizontalLeft" :aria-label="t('log.horizontal')" @input="onHorizontalInput" />
    <div class="log-note">{{ t('log.note') }}</div>
  </section>
</template>

<style scoped>
.log-viewer { display: flex; flex-direction: column; flex: 1; min-width: 0; min-height: 0; height: 100%; background: var(--surface); color: var(--text); }
.log-toolbar, .log-searchbar, .log-source-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; padding: 8px 12px; flex-shrink: 0; border-bottom: 1px solid var(--border); }
.log-title { font-weight: 600; margin-right: 8px; }
.log-search-input { flex: 1; min-width: 140px; height: 26px; padding: 2px 8px; border: 1px solid var(--border); border-radius: 4px; color: var(--text); background: var(--surface); }
.log-source-panel { display: flex; flex-direction: column; max-height: 200px; flex-shrink: 0; border-bottom: 1px solid var(--border); }
.log-source-list { overflow-y: auto; min-height: 0; padding: 0 12px 6px; }
.log-source { display: flex; gap: 6px; align-items: center; padding: 3px 0; }
.log-source-path { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; }
.log-status { display: flex; gap: 12px; padding: 4px 12px; font-size: 12px; color: var(--text2); flex-shrink: 0; }
.log-errors { max-height: 120px; overflow-y: auto; flex-shrink: 0; }
.log-error { padding: 4px 12px; color: #d94849; font-size: 12px; flex-shrink: 0; }
.log-rows { display: grid; grid-template-columns: minmax(max-content, 1fr); align-content: start; flex: 1; min-width: 0; min-height: 0; overflow-y: auto; overflow-x: auto; }
.log-rows.log-wrap { grid-template-columns: minmax(0, 1fr); overflow-x: hidden; }
.log-row { display: flex; min-height: 22px; }
.log-origin { position: sticky; left: 0; z-index: 1; width: 80px; flex-shrink: 0; border: none; border-right: 1px solid var(--border); padding: 0 8px; color: var(--text2); background: var(--chrome); cursor: pointer; font-size: 11px; white-space: nowrap; overflow: hidden; text-align: right; }
.log-with-file-names .log-origin { width: 180px; }
.log-current-row .log-origin, .log-current-line { font-weight: 600; color: var(--text); }
.log-content { flex-grow: 1; flex-shrink: 0; min-width: 0; }
.log-wrap .log-content { flex-shrink: 1; }
.log-text { display: block; margin: 0; padding: 0 12px; white-space: pre; user-select: text; cursor: text; font-family: inherit; font-size: inherit; line-height: inherit; }
.log-wrap .log-text { white-space: pre-wrap; overflow-wrap: anywhere; }
.log-horizontal { display: block; flex-shrink: 0; height: 16px; margin: 0 12px; }
.log-row-focused { background: rgba(255, 180, 60, 0.18); }
.log-clipped { color: #c47f17; }
.log-empty { padding: 16px; color: var(--text2); }
.log-note { padding: 4px 12px; color: var(--text2); font-size: 11px; border-top: 1px solid var(--border); flex-shrink: 0; }
</style>
