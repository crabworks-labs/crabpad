<script setup lang="ts">
/** 菜单栏（P2 Task 1）：文件/编辑/视图/格式化/帮助五组下拉。
 * 交互：点击展开、点击外部关闭、已展开时 hover 切换、Esc 关闭；
 * 文件菜单实装（打开/保存/另存为/最近文件子菜单/退出），格式化菜单实装
 * （JSON 格式化/压缩、SQL 格式化、Markdown 整理——P2 Task 4，作用于当前标签），
 * 编辑菜单实装（查找——P2 Task 6 多条件查找面板），
 * 视图菜单实装（Markdown 预览——P3 分屏 / 深色模式——P3 可勾选项 / 设置 /
 * 字号增减——P2 Task 5，快捷键提示取自 settings 键位表），
 * 帮助菜单实装（关于 CrabPad）。
 */

import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { sendFileOpen, sendRecentFiles } from '../bridge/client'
import type { KeyAction } from '../bridge/protocol'
import { basename, useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

/** 下拉条目：item=普通项；sep=分隔线；recent=最近文件（hover 弹子菜单）；
 * checkable=可勾选项（常驻勾选列，checked 时显示 ✓，如「深色模式」） */
interface MenuEntry {
  kind: 'item' | 'sep' | 'recent'
  label?: string
  shortcut?: string
  disabled?: boolean
  checkable?: boolean
  checked?: boolean
  action?: () => void
}

interface MenuDef {
  id: string
  label: string
  entries: MenuEntry[]
}

const emit = defineEmits<{ openSettings: [] }>()

const docs = useDocuments()
const settings = useSettings()
const ui = useUi()
const root = ref<HTMLElement | null>(null)
/** 当前展开的菜单 id（null=全部收起） */
const openId = ref<string | null>(null)

/** 快捷键提示统一取键位表（自定义后菜单提示同步；空串 = 无快捷键则隐藏） */
function hint(action: KeyAction): string | undefined {
  const key = settings.keyFor(action)
  return key === '' ? undefined : key
}

const menus = computed<MenuDef[]>(() => [
  {
    id: 'file',
    label: '文件',
    entries: [
      { kind: 'item', label: '打开', shortcut: hint('open'), action: () => sendFileOpen() },
      {
        kind: 'item',
        label: '保存',
        shortcut: hint('save'),
        disabled: !docs.activeTab,
        action: () => docs.saveActive(),
      },
      {
        kind: 'item',
        label: '另存为',
        shortcut: hint('saveAs'),
        disabled: !docs.activeTab,
        action: () => docs.saveAsActive(),
      },
      { kind: 'sep' },
      { kind: 'recent' },
      { kind: 'sep' },
      { kind: 'item', label: '退出', action: () => docs.closeAllForExit() },
    ],
  },
  {
    id: 'edit',
    label: '编辑',
    entries: [
      {
        kind: 'item',
        label: '查找',
        shortcut: hint('find'),
        disabled: !docs.activeTab,
        action: () => ui.openFindPanel(), // P2 Task 6：多条件查找面板（非模态）
      },
    ],
  },
  {
    id: 'view',
    label: '视图',
    entries: [
      {
        kind: 'item',
        label: 'Markdown 预览',
        shortcut: hint('preview'),
        action: () => ui.togglePreview(), // P3：分屏预览（仅 Markdown 标签生效，App.vue 分屏条件）
      },
      {
        kind: 'item',
        label: '深色模式',
        checkable: true,
        checked: settings.editor.theme === 'dark',
        action: () => settings.toggleTheme(), // P3：深浅主题（全局 CSS + Monaco 双侧消费）
      },
      { kind: 'item', label: '设置', shortcut: hint('settings'), action: () => emit('openSettings') },
      { kind: 'sep' },
      {
        kind: 'item',
        label: '字号增大',
        shortcut: 'Ctrl+=',
        action: () => settings.bumpFontSize(1),
      },
      {
        kind: 'item',
        label: '字号减小',
        shortcut: 'Ctrl+-',
        action: () => settings.bumpFontSize(-1),
      },
    ],
  },
  {
    id: 'format',
    label: '格式化',
    entries: [
      {
        kind: 'item',
        label: 'JSON 格式化',
        shortcut: hint('formatJson'),
        disabled: !docs.activeTab,
        action: () => docs.formatActive('json', 'format'),
      },
      {
        kind: 'item',
        label: 'JSON 压缩',
        disabled: !docs.activeTab,
        action: () => docs.formatActive('json', 'minify'),
      },
      { kind: 'sep' },
      {
        kind: 'item',
        label: 'SQL 格式化',
        shortcut: hint('formatSql'),
        disabled: !docs.activeTab,
        action: () => docs.formatActive('sql', 'format'),
      },
      {
        kind: 'item',
        label: 'Markdown 整理',
        shortcut: hint('formatMd'),
        disabled: !docs.activeTab,
        action: () => docs.formatActive('markdown', 'format'),
      },
    ],
  },
  {
    id: 'help',
    label: '帮助',
    entries: [
      { kind: 'item', label: '关于 CrabPad', action: () => window.alert('CrabPad 2.0 (P2)') },
    ],
  },
])

function open(id: string): void {
  openId.value = id
  if (id === 'file') sendRecentFiles() // 展开文件菜单时刷新最近文件（宿主回包后响应式更新）
}

/** 标题按下开/收；mousedown 阻止默认，避免菜单抢走编辑器焦点 */
function toggle(id: string): void {
  if (openId.value === id) {
    openId.value = null
  } else {
    open(id)
  }
}

/** 已有菜单展开时，hover 其他标题即切换 */
function hoverSwitch(id: string): void {
  if (openId.value !== null && openId.value !== id) open(id)
}

function choose(entry: MenuEntry): void {
  if (entry.disabled) return
  entry.action?.()
  openId.value = null
}

function openRecent(path: string): void {
  sendFileOpen(path)
  openId.value = null
}

function onDocMousedown(ev: MouseEvent): void {
  if (root.value && !root.value.contains(ev.target as Node)) openId.value = null
}

function onDocKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape' && openId.value !== null) openId.value = null
}

onMounted(() => {
  document.addEventListener('mousedown', onDocMousedown)
  document.addEventListener('keydown', onDocKeydown)
})

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onDocMousedown)
  document.removeEventListener('keydown', onDocKeydown)
})
</script>

<template>
  <nav ref="root" class="menubar">
    <div v-for="m in menus" :key="m.id" class="menu-root">
      <button
        class="menu-title"
        :class="{ open: openId === m.id }"
        type="button"
        @mousedown.prevent="toggle(m.id)"
        @mouseenter="hoverSwitch(m.id)"
      >
        {{ m.label }}
      </button>

      <div v-if="openId === m.id" class="dropdown">
        <template v-for="(entry, i) in m.entries" :key="i">
          <div v-if="entry.kind === 'sep'" class="menu-sep"></div>

          <div v-else-if="entry.kind === 'recent'" class="menu-item has-sub">
            <span class="mi-label">最近文件</span>
            <span class="mi-arrow">&#x25B8;</span>
            <div class="submenu">
              <button
                v-for="f in docs.recentFiles"
                :key="f"
                class="menu-item"
                type="button"
                :title="f"
                @click="openRecent(f)"
              >
                <span class="mi-label">{{ basename(f) }}</span>
              </button>
              <div v-if="docs.recentFiles.length === 0" class="menu-item disabled">
                <span class="mi-label">暂无最近文件</span>
              </div>
            </div>
          </div>

          <button
            v-else
            class="menu-item"
            :class="{ disabled: entry.disabled }"
            type="button"
            :disabled="entry.disabled"
            @click="choose(entry)"
          >
            <span v-if="entry.checkable" class="mi-check">{{ entry.checked ? '✓' : '' }}</span>
            <span class="mi-label">{{ entry.label }}</span>
            <span v-if="entry.shortcut" class="mi-shortcut">{{ entry.shortcut }}</span>
          </button>
        </template>
      </div>
    </div>
  </nav>
</template>
