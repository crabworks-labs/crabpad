<script setup lang="ts">
/** 右键菜单（P4）：单一实例按 contextMenu.kind 分两种形态，
 * 定位/翻转/关闭交互共用（fixed + 事后校正；点击外部/Esc/滚动/失焦关闭）。
 * - editor：接管编辑器内置英文菜单（create options contextmenu:false），
 *   条目分两组：剪贴板组（剪切/复制/粘贴/全选，编辑器内置 actions，仅可编辑标签）
 *   + 格式化项（formatUnified 统一入口）+ 插件命令组（menu:'context' 贡献，
 *   commands[].lang 按当前标签有效语言过滤、titleKey 走 i18n）+ BOM 组（IDEA 式
 *   移除/添加，不可用置灰可见，与状态栏菜单同一套 bomRules）。
 * - tab：标签右键（TabBar 驱动）：关闭/关闭左侧/关闭右侧/关闭其他/全部关闭；
 *   按 tabId 于点击瞬间重查（菜单存续期间标签开关会使索引失效），
 *   全部文案走 i18n 随界面语言。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { t, tf } from '../i18n'
import { copyText } from '../clipboard'
import { pluginCommandDefs, commandLabel, sniffViaRegistry } from '../plugins/registry'
import { canAddBom, canRemoveBom } from '../stores/bomRules'
import { ENCODINGS, canConvert, canReinterpret } from '../stores/encRules'
import { basename, useDocuments } from '../stores/documents'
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

/** 可编辑普通标签（大文件只读/空标签无剪贴板操作） */
const editable = computed(() => docs.activeTab !== null && docs.activeTab.large !== true && !ui.logViewActive)

/** 标签右键目标（tabId 重查；null = 目标标签已关闭，菜单条目全部禁用） */
const ctxTab = computed(() => {
  const m = ui.contextMenu
  if (m === null || m.kind !== 'tab') return null
  return docs.tabs.find((tab) => tab.id === m.tabId) ?? null
})

function fmtShortcut(): string | undefined {
  const key = settings.keyFor('formatDocument')
  return key === '' ? undefined : key
}

const entries = computed<CtxEntry[]>(() => {
  if (ui.contextMenu?.kind === 'tab') {
    const tab = ctxTab.value
    const i = tab === null ? -1 : docs.tabs.indexOf(tab)
    const noLeft = i <= 0
    const noRight = tab === null || i === docs.tabs.length - 1
    const copyDisabled = tab === null || tab.path === null
    return [
      { kind: 'item', label: t('tab.close'), disabled: tab === null, action: () => tab !== null && void docs.closeTab(docs.tabs.indexOf(tab)) },
      { kind: 'sep' },
      { kind: 'item', label: t('tab.closeLeft'), disabled: noLeft, action: () => tab !== null && void docs.closeLeftTabs(tab.id) },
      { kind: 'item', label: t('tab.closeRight'), disabled: noRight, action: () => tab !== null && void docs.closeRightTabs(tab.id) },
      { kind: 'item', label: t('tab.closeOthers'), disabled: docs.tabs.length <= 1 || tab === null, action: () => tab !== null && void docs.closeOtherTabs(tab.id) },
      { kind: 'sep' },
      { kind: 'item', label: t('tab.closeAll'), disabled: docs.tabs.length === 0, action: () => void docs.closeAllTabs() },
      // 复制路径/文件名（未保存标签无路径，置灰可见）
      { kind: 'sep' },
      { kind: 'item', label: t('tab.copyPath'), disabled: copyDisabled, action: () => { if (tab !== null && tab.path !== null) void copyText(tab.path) } },
      { kind: 'item', label: t('tab.copyName'), disabled: copyDisabled, action: () => { if (tab !== null && tab.path !== null) void copyText(basename(tab.path)) } },
    ]
  }
  const out: CtxEntry[] = [
    { kind: 'item', label: t('cm.cut'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardCutAction') },
    { kind: 'item', label: t('cm.copy'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardCopyAction') },
    { kind: 'item', label: t('cm.paste'), disabled: !editable.value, action: () => docs.runEditorAction('editor.action.clipboardPasteAction') },
    { kind: 'item', label: t('cm.selectAll'), disabled: docs.activeTab === null, action: () => docs.runEditorAction('editor.action.selectAll') },
    { kind: 'sep' },
  ]
  if (docs.activeTab !== null) {
    out.push({ kind: 'item', label: t('menu.formatDoc'), disabled: !editable.value, action: () => docs.formatUnified() })
    // 插件命令组（menu === 'context'；commands[].lang 按当前标签有效语言过滤：
    // model 语言 id 非 plaintext 取之，plaintext 按内容嗅探——对齐宿主识别口径）
    const active = docs.activeTab
    const modelLang = active.model.getLanguageId()
    const effectiveLang = modelLang !== 'plaintext' ? modelLang : sniffViaRegistry(active.model.getValue())
    const ctxCmds = pluginCommandDefs().filter(
      (c) => c.def.menu === 'context' && (c.def.lang === undefined || c.def.lang === effectiveLang),
    )
    if (ctxCmds.length > 0) {
      out.push({ kind: 'sep' })
      for (const c of ctxCmds) {
        out.push({ kind: 'item', label: commandLabel(c.def), disabled: !editable.value, action: () => void docs.formatPluginCommand(c.id) })
      }
    }
    // BOM 组（IDEA 式文件级操作；不可用置灰可见——GBK 无 BOM 概念、大文件/切片
    // 禁用，与状态栏菜单同一套 bomRules；动作 = setBom 内存标志+置脏随下次保存落盘）
    out.push({ kind: 'sep' })
    out.push({ kind: 'item', label: t('bom.remove'), disabled: !canRemoveBom(active), action: () => docs.setBom(false) })
    out.push({ kind: 'item', label: t('bom.add'), disabled: !canAddBom(active), action: () => docs.setBom(true) })
    // 编码组（编码转换：以…重读 + 转为…保存；与状态栏编码菜单同一套 encRules——
    // 大文件/切片标签整组隐藏（状态栏侧仍置灰可见保可发现性）；未保存标签隐藏
    // 重读组（无磁盘重读对象）；当前编码置灰防误操作）
    if (active.sliceOf === undefined && active.large !== true) {
      out.push({ kind: 'sep' })
      if (active.path !== null) {
        for (const enc of ENCODINGS) {
          out.push({ kind: 'item', label: tf('enc.rereadItem', enc), disabled: !canReinterpret(active, enc), action: () => void docs.reinterpretAs(enc) })
        }
      }
      for (const enc of ENCODINGS) {
        out.push({ kind: 'item', label: tf('enc.convertItem', enc), disabled: !canConvert(active, enc), action: () => docs.convertEncoding(enc) })
      }
    }
  }
  return out
})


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
