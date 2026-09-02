<script setup lang="ts">
/** 编辑器右键菜单（P4）：接管 Monaco 内置英文菜单（create options contextmenu:false），
 * 全部文案走 i18n 随界面语言。条目分两组：
 * - 剪贴板组：剪切/复制/粘贴/全选（Monaco 内置 actions，仅可编辑标签）
 * - 格式化组：格式化（formatUnified 统一入口）；JSON 标签附 压缩/转义/去转义
 *   （宿主 lang.rs 执行，escape/unescape 为 JSON 字符串字面量互转）
 * 交互：点击外部/Esc/滚动/窗口失焦关闭；菜单项执行后关闭。
 * 边界翻转：右侧/底部溢出时向左/向上展开（fixed 定位 + 事后校正）。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { FormatAction, FormatKind } from '../bridge/protocol'
import { t } from '../i18n'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

interface CtxEntry {
  kind: 'item' | 'sep'
  label?: string
  disabled?: boolean
  action?: () => void
}

const ui = useUi()
const docs = useDocuments()
const settings = useSettings()

const root = ref<HTMLElement | null>(null)

/** 当前标签是否 JSON（打开时宿主识别 + 嗅探单向升级都会写 format 名） */
const isJsonTab = computed(() => docs.activeTab?.format === 'JSON')
/** 可编辑普通标签（大文件只读/空标签无剪贴板操作） */
const editable = computed(() => docs.activeTab !== null && docs.activeTab.large !== true)

function fmtShortcut(): string | undefined {
  const key = settings.keyFor('formatDocument')
  return key === '' ? undefined : key
}

const entries = computed<CtxEntry[]>(() => {
  const out: CtxEntry[] = [
    { kind: 'item', label: t('cm.cut'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardCutAction') },
    { kind: 'item', label: t('cm.copy'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardCopyAction') },
    { kind: 'item', label: t('cm.paste'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardPasteAction') },
    { kind: 'item', label: t('cm.selectAll'), disabled: docs.activeTab === null, action: () => docs.runEditorAction('editor.action.selectAll') },
    { kind: 'sep' },
  ]
  if (docs.activeTab !== null) {
    out.push({ kind: 'item', label: t('menu.formatDoc'), disabled: !editable.value, action: () => docs.formatUnified() })
    if (isJsonTab.value) {
      out.push({ kind: 'item', label: t('menu.jsonMinify'), action: () => fmt('json', 'minify') })
      out.push({ kind: 'item', label: t('cm.jsonEscape'), action: () => fmt('json', 'escape') })
      out.push({ kind: 'item', label: t('cm.jsonUnescape'), action: () => fmt('json', 'unescape') })
    }
  }
  return out
})

function fmt(format: FormatKind, action: FormatAction): void {
  docs.formatActive(format, action)
}

function choose(entry: CtxEntry): void {
  if (entry.kind === 'sep' || entry.disabled) return
  entry.action?.()
  ui.closeContextMenu()
}

/* ---- 定位：fixed + 右/下溢出翻转（渲染后按实际尺寸校正，等宽跳动可忽略） ---- */
const pos = ref({ x: 0, y: 0 })

watch(
  () => ui.contextMenu,
  (m) => {
    if (m === null) return
    pos.value = { x: m.x, y: m.y }
    // 下一帧菜单已渲染：按实际尺寸翻转（宽 ~232 高 ~320 的保守下限）
    requestAnimationFrame(() => {
      const el = root.value
      if (el === null) return
      const { innerWidth, innerHeight } = window
      const r = el.getBoundingClientRect()
      const p = { ...pos.value }
      if (p.x + r.width > innerWidth - 4) p.x = Math.max(4, innerWidth - r.width - 4)
      if (p.y + r.height > innerHeight - 4) p.y = Math.max(4, innerHeight - r.height - 4)
      pos.value = p
    })
  },
)

/* ---- 关闭：点击外部 / Esc / 滚动（菜单不跟随）/ 窗口失焦 ---- */
function onDocMousedown(ev: MouseEvent): void {
  if (ui.contextMenu === null) return
  if (root.value !== null && !root.value.contains(ev.target as Node)) ui.closeContextMenu()
}

function onDocKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape' && ui.contextMenu !== null) ui.closeContextMenu()
}

function closeOnExternal(): void {
  if (ui.contextMenu !== null) ui.closeContextMenu()
}

onMounted(() => {
  document.addEventListener('mousedown', onDocMousedown, true)
  document.addEventListener('keydown', onDocKeydown, true)
  window.addEventListener('blur', closeOnExternal)
  window.addEventListener('wheel', closeOnExternal, true)
})

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onDocMousedown, true)
  document.removeEventListener('keydown', onDocKeydown, true)
  window.removeEventListener('blur', closeOnExternal)
  window.removeEventListener('wheel', closeOnExternal, true)
})
</script>

<template>
  <div v-if="ui.contextMenu !== null" ref="root" class="ctx-menu" :style="{ left: `${pos.x}px`, top: `${pos.y}px` }">
    <template v-for="(entry, i) in entries" :key="i">
      <div v-if="entry.kind === 'sep'" class="menu-sep"></div>
      <button
        v-else
        class="menu-item"
        type="button"
        :class="{ disabled: entry.disabled }"
        :disabled="entry.disabled"
        @click="choose(entry)"
      >
        <span class="mi-check"></span>
        <span class="mi-label">{{ entry.label }}</span>
        <span v-if="entry.label === t('menu.formatDoc') && fmtShortcut()" class="mi-shortcut">{{ fmtShortcut() }}</span>
      </button>
    </template>
  </div>
</template>
