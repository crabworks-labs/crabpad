<script setup lang="ts">
/** 菜单栏（P2 Task 1）：文件/编辑/视图/运行/工具/帮助六组下拉。
 * 交互（Element UI 水平菜单语义）：悬停标题即展开、悬停其他标题直接切换、
 * 指针离开菜单区收起；点击仍可开/收，Esc/点击外部关闭。
 * 文件菜单实装（打开/保存/另存为/最近文件子菜单/打开文件夹为工作区/打印/退出），
 * 编辑菜单实装（查找/文件间查找/注释/大小写/行操作子菜单——P4，行操作四键与列模式
 * 走 IDEA 键位：Ctrl+D/Ctrl+Y/Alt+Shift+↑↓/Alt+Shift+Insert，捕获期分发见 App.vue），
 * 视图菜单实装（Markdown 预览/深色模式/分屏对照/工作区侧栏/设置/字号增减），
 * 运行菜单实装（运行命令……P4），
 * 工具菜单实装（会议纪要……M1 会议模式全屏工作台入口），
 * 帮助菜单实装（关于 CrabPad）。
 * 格式化菜单（P4 移除）：功能并入编辑器右键菜单（ContextMenu.vue，随界面语言；
 * 快捷键 formatDocument 仍在 App.vue 全局分发）。
 */

import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { sendDiffPick, sendFileOpen, sendRecentFiles, sendRecentWorkspaces, sendWorkspaceOpen, sendWorkspaceOpenPath, sendWorkspaceRemove } from '../bridge/client'
import type { KeyAction } from '../bridge/protocol'
import { t, tf } from '../i18n'
import { alertBox, confirmBox } from '../msgbox'
import { executePluginCommand, pluginCommandDefs, pluginThemes } from '../plugins/registry'
import { usePlugins } from '../stores/plugins'
import { basename, useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'
import { useMeeting } from '../meeting/store'

/** 下拉条目：item=普通项；sep=分隔线；recent=最近文件（hover 弹子菜单）；
 * recentWorkspace=最近工作区（hover 弹子菜单，P4 后迭代）；
 * submenu=通用子菜单（P4 行操作，子条目同构支持 shortcut）；
 * checkable=可勾选项（✓ 显于勾选占位列）；模板统一 [勾选占位][label][shortcut][▸] */
interface MenuEntry {
  kind: 'item' | 'sep' | 'recent' | 'recentWorkspace' | 'submenu'
  label?: string
  shortcut?: string
  disabled?: boolean
  checkable?: boolean
  checked?: boolean
  action?: () => void
  /** submenu 子条目（kind='submenu' 时存在） */
  children?: MenuEntry[]
}

interface MenuDef {
  id: string
  label: string
  entries: MenuEntry[]
}

const emit = defineEmits<{ openSettings: []; openAbout: []; print: []; openMeeting: [] }>()

const docs = useDocuments()

/** 菜单「退出」：会议进行中先确认（与标题栏 ✕ 同守卫，P0 修复） */
async function exitApp(): Promise<void> {
  const meeting = useMeeting()
  if (meeting.isActive) {
    const ok = await confirmBox(t('meeting.confirmWindowClose'), { kind: 'warn', danger: true })
    if (!ok) return
  }
  docs.closeAllForExit()
}

const settings = useSettings()
const ui = useUi()
const pluginsStore = usePlugins()
const root = ref<HTMLElement | null>(null)
/** 当前展开的菜单 id（null=全部收起） */
const openId = ref<string | null>(null)

/** 指针离开菜单区即收起（原生桌面菜单语义）。宿主派发 mouseenter/mouseleave；
 * 下拉是 nav 的后代，指针移入下拉不会触发 leave，无需定时器。
 * 注意：原生渲染壳里 setTimeout 是计数桩（回调不执行），不要用宽限定时器。 */
function closeMenu(): void {
  openedByHover.value = false
  openId.value = null
}

/** 快捷键提示统一取键位表（自定义后菜单提示同步；空串 = 无快捷键则隐藏） */
function hint(action: KeyAction): string | undefined {
  const key = settings.keyFor(action)
  return key === '' ? undefined : key
}

/** 需要可编辑普通标签（P4：行操作/编辑动作禁用条件统一） */
const noEditable = computed(() => {
  const t = docs.activeTab
  return t === null || t.large === true
})

/** 编辑器内置编辑动作包装（大小写/注释/行移动） */
function editorAction(id: string): () => void {
  return () => docs.runEditorAction(id)
}

/** 插件命令条目（P-B：menu === 'edit' | 'view' 的命令注入菜单栏；有命令时前置 sep） */
function pluginMenuEntries(menu: 'edit' | 'view'): MenuEntry[] {
  // 依赖 plugins store 的 ready：插件装载完成后 menus computed 重算（registry Map 非响应式）
  if (!pluginsStore.ready) return []
  const cmds = pluginCommandDefs().filter((c) => c.def.menu === menu)
  if (cmds.length === 0) return []
  const entries: MenuEntry[] = cmds.map((c) => ({
    kind: 'item' as const,
    label: c.def.title,
    shortcut: c.def.key === '' || c.def.key === undefined ? undefined : c.def.key,
    action: () => void runPluginCommand(c.id),
  }))
  return [{ kind: 'sep' as const }, ...entries]
}

/** 插件命令运行（P-B）：执行失败/超时弹窗提示，不崩溃（spec 错误语义） */
async function runPluginCommand(id: string): Promise<void> {
  try {
    await executePluginCommand(id)
  } catch (err) {
    void alertBox(tf('plugin.cmdFail', id, err instanceof Error ? err.message : String(err)), { kind: 'error' })
  }
}

const menus = computed<MenuDef[]>(() => [
  {
    id: 'file',
    label: t('menu.file'),
    entries: [
      { kind: 'item', label: t('menu.new'), shortcut: hint('newFile'), action: () => docs.newTab() },
      { kind: 'item', label: t('menu.open'), shortcut: hint('open'), action: () => sendFileOpen() },
      {
        kind: 'item',
        label: t('menu.save'),
        shortcut: hint('save'),
        disabled: !docs.activeTab,
        action: () => docs.saveActive(),
      },
      {
        kind: 'item',
        label: t('menu.saveAs'),
        shortcut: hint('saveAs'),
        disabled: !docs.activeTab,
        action: () => docs.saveAsActive(),
      },
      { kind: 'sep' },
      { kind: 'recent' },
      { kind: 'sep' },
      { kind: 'item', label: t('menu.openWorkspace'), action: () => sendWorkspaceOpen() },
      { kind: 'recentWorkspace' },
      { kind: 'sep' },
      { kind: 'item', label: t('menu.print'), shortcut: 'Ctrl+P', disabled: !docs.activeTab, action: () => emit('print') },
      { kind: 'sep' },
      { kind: 'item', label: t('menu.exit'), action: () => void exitApp() },
    ],
  },
  {
    id: 'edit',
    label: t('menu.edit'),
    entries: [
      {
        kind: 'item',
        label: t('menu.find'),
        shortcut: hint('find'),
        disabled: !docs.activeTab,
        action: () => ui.openFindPanel(), // P2 Task 6：多条件查找面板（非模态）
      },
      {
        kind: 'item',
        label: t('menu.searchFiles'),
        shortcut: hint('searchFiles'),
        action: () => ui.openSearchFiles(), // P4：跨文件查找面板
      },
      { kind: 'sep' },
      {
        kind: 'item',
        label: t('menu.lineComment'),
        shortcut: hint('lineComment'),
        disabled: noEditable.value,
        action: editorAction('editor.action.commentLine'),
      },
      {
        kind: 'item',
        label: t('menu.blockComment'),
        shortcut: hint('blockComment'),
        disabled: noEditable.value,
        action: editorAction('editor.action.blockComment'),
      },
      { kind: 'sep' },
      {
        kind: 'item',
        label: t('menu.upper'),
        shortcut: hint('upper'),
        disabled: noEditable.value,
        action: editorAction('editor.action.transformToUppercase'),
      },
      {
        kind: 'item',
        label: t('menu.lower'),
        shortcut: hint('lower'),
        disabled: noEditable.value,
        action: editorAction('editor.action.transformToLowercase'),
      },
      {
        kind: 'item',
        label: t('menu.titlecase'),
        shortcut: hint('titlecase'),
        disabled: noEditable.value,
        action: editorAction('editor.action.transformToTitlecase'),
      },
      { kind: 'sep' },
      {
        kind: 'submenu',
        label: t('menu.lineOps'),
        disabled: noEditable.value,
        children: [
          { kind: 'item', label: t('menu.sortAsc'), shortcut: hint('sortAsc'), action: () => docs.applyLineTransform('sortAsc') },
          { kind: 'item', label: t('menu.sortDesc'), shortcut: hint('sortDesc'), action: () => docs.applyLineTransform('sortDesc') },
          { kind: 'item', label: t('menu.dedup'), shortcut: hint('dedup'), action: () => docs.applyLineTransform('dedup') },
          { kind: 'item', label: t('menu.rmEmpty'), shortcut: hint('rmEmpty'), action: () => docs.applyLineTransform('rmEmpty') },
          { kind: 'item', label: t('menu.transpose'), shortcut: hint('transpose'), action: () => docs.transposeLines() },
          { kind: 'sep' },
          { kind: 'item', label: t('menu.moveUp'), shortcut: hint('moveLineUp'), action: editorAction('editor.action.moveLinesUpAction') },
          { kind: 'item', label: t('menu.moveDown'), shortcut: hint('moveLineDown'), action: editorAction('editor.action.moveLinesDownAction') },
          { kind: 'item', label: t('menu.copyLine'), shortcut: hint('copyLine'), action: editorAction('editor.action.copyLinesDownAction') },
          { kind: 'item', label: t('menu.deleteLine'), shortcut: hint('deleteLine'), action: editorAction('editor.action.deleteLines') },
        ],
      },
      { kind: 'sep' },
      {
        kind: 'item',
        label: t('menu.columnMode'),
        shortcut: hint('columnMode'),
        checkable: true,
        checked: settings.editor.columnMode,
        action: () => settings.toggleColumnMode(), // P4：列选择开关（全局，IDEA 键位 Alt+Shift+Insert 同款）
      },
      ...pluginMenuEntries('edit'),
    ],
  },
  {
    id: 'view',
    label: t('menu.view'),
    entries: [
      {
        kind: 'item',
        label: t('menu.preview'),
        shortcut: hint('preview'),
        action: () => ui.togglePreview(), // P3：分屏预览（仅 Markdown 标签生效，App.vue 分屏条件）
      },
      {
        kind: 'item',
        label: t('menu.previewFullscreen'),
        checkable: true,
        checked: ui.previewFullscreen,
        // 预览未开时先经 togglePreviewFullscreen 自动开预览；无预览语言标签时无意义
        disabled: docs.activeTab === null,
        action: () => ui.togglePreviewFullscreen(),
      },
      {
        kind: 'item',
        label: t('menu.split'),
        checkable: true,
        checked: ui.splitView,
        // 对比模式互斥（EditorHost 进入对比时自动关 splitView；此处防手动再开）
        disabled: docs.activeTab?.diffTarget !== undefined,
        action: () => ui.toggleSplitView(), // P4：同文件双视图
      },
      {
        kind: 'item',
        // P4 文件对比：选另一文件与当前标签对比（DiffEditor：左目标只读/右当前可编辑）
        label: t('menu.diffWith'),
        disabled: noEditable.value || docs.activeTab?.diffTarget !== undefined,
        action: () => sendDiffPick(),
      },
      {
        kind: 'item',
        label: t('menu.diffExit'),
        disabled: docs.activeTab?.diffTarget === undefined,
        action: () => docs.stopDiff(),
      },
      {
        kind: 'item',
        label: t('menu.workspacePane'),
        checkable: true,
        checked: ui.workspaceVisible,
        action: () => {
          ui.workspaceVisible = !ui.workspaceVisible
        }, // P4 后迭代：侧栏开关（无根时展开显示空态引导）
      },
      // P4 后迭代：主题子菜单（P3 深浅 + 护眼三值）
      {
        kind: 'submenu' as const,
        label: t('menu.theme'),
        children: [
          {
            kind: 'item' as const,
            label: t('menu.themeLight'),
            checkable: true,
            checked: settings.editor.theme === 'light',
            action: () => settings.setTheme('light'),
          },
          {
            kind: 'item' as const,
            label: t('menu.themeGreen'),
            checkable: true,
            checked: settings.editor.theme === 'green',
            action: () => settings.setTheme('green'),
          },
          {
            kind: 'item' as const,
            label: t('menu.themeDark'),
            checkable: true,
            checked: settings.editor.theme === 'dark',
            action: () => settings.setTheme('dark'),
          },
        ],
      },
      // P-C-2 插件主题子菜单（chrome CSS 变量覆盖层；'' = 无）
      ...(pluginsStore.ready && pluginThemes.length > 0
        ? [{
            kind: 'submenu' as const,
            label: t('menu.pluginThemes'),
            children: [
              {
                kind: 'item' as const,
                label: t('menu.pluginThemeNone'),
                checkable: true,
                checked: settings.editor.pluginTheme === '',
                action: () => {
                  settings.editor.pluginTheme = ''
                  settings.persistEditorSoon()
                },
              },
              { kind: 'sep' as const },
              ...pluginThemes.map((th) => ({
                kind: 'item' as const,
                label: th.label,
                checkable: true,
                checked: settings.editor.pluginTheme === th.id,
                action: () => {
                  settings.editor.pluginTheme = th.id
                  settings.persistEditorSoon()
                },
              })),
            ],
          }]
        : []),
      {
        kind: 'item',
        label: t('menu.wordWrap'),
        shortcut: hint('wordWrap'),
        checkable: true,
        checked: settings.editor.wordWrap,
        action: () => settings.toggleWordWrap(), // P4：自动换行（列模式期间被强制 off）
      },
      { kind: 'item', label: t('menu.settings'), shortcut: hint('settings'), action: () => emit('openSettings') },
      { kind: 'sep' },
      {
        kind: 'item',
        label: t('menu.fontUp'),
        shortcut: 'Ctrl+=',
        action: () => settings.bumpFontSize(1),
      },
      {
        kind: 'item',
        label: t('menu.fontDown'),
        shortcut: 'Ctrl+-',
        action: () => settings.bumpFontSize(-1),
      },
      ...pluginMenuEntries('view'),
    ],
  },
  {
    id: 'run',
    label: t('menu.run'),
    entries: [
      { kind: 'item', label: t('menu.runCommand'), action: () => ui.openRunDialog() },
    ],
  },
  {
    id: 'tools',
    label: t('menu.tools'),
    entries: [
      // 会议模式全屏工作台（M1）：进入即建会，ASR 未配置不阻塞（纯手工记录可用）
      { kind: 'item', label: t('menu.meeting'), action: () => emit('openMeeting') },
    ],
  },
  {
    id: 'help',
    label: t('menu.help'),
    entries: [
      { kind: 'item', label: t('menu.about'), action: () => emit('openAbout') },
    ],
  },
])

/** 当前下拉是否由悬停打开：悬停开→首次按下不收（否则真鼠标移入的
 * mousemove 先 hoverOpen、随后的 mousedown toggle 立即收起，首击永远无效）。 */
const openedByHover = ref(false)

function open(id: string): void {
  openId.value = id
  // 展开文件菜单时刷新最近文件/工作区（宿主回包后响应式更新）
  if (id === 'file') {
    sendRecentFiles()
    sendRecentWorkspaces()
  }
}

/** 标题按下开/收；mousedown 阻止默认，避免菜单抢走编辑器焦点 */
function toggle(id: string): void {
  if (openId.value === id) {
    if (openedByHover.value) {
      openedByHover.value = false
      return
    }
    closeMenu()
  } else {
    openedByHover.value = false
    open(id)
  }
}

/** 悬停标题即展开（Element UI 水平菜单语义）；已展开其他菜单则直接切换。
 * 收起由 nav 的 mouseleave 负责——下拉/子菜单是 nav 后代，指针移入不触发 leave；
 * 宿主侧 hover 命中用解析副本（含 CSS z-index），越出 nav 矩形的下拉也能命中。 */
function hoverOpen(id: string): void {
  if (openId.value !== id) {
    openedByHover.value = true
    open(id)
  }
}

function choose(entry: MenuEntry): void {
  if (entry.disabled) return
  entry.action?.()
  closeMenu()
}

function openRecent(path: string): void {
  sendFileOpen(path)
  closeMenu()
}

function openRecentWorkspace(path: string): void {
  sendWorkspaceOpenPath(path)
  closeMenu()
}

/** 从最近工作区列表移除记录（仅删记录，不打扰当前工作区；菜单保持展开） */
function removeRecentWorkspace(path: string): void {
  sendWorkspaceRemove(path)
}

function onDocMousedown(ev: MouseEvent): void {
  if (root.value && !root.value.contains(ev.target as Node)) closeMenu()
}

function onDocKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape' && openId.value !== null) closeMenu()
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
  <nav ref="root" class="menubar" @mouseleave="closeMenu">
    <div v-for="m in menus" :key="m.id" class="menu-root">
      <button
        class="menu-title"
        :class="{ open: openId === m.id }"
        type="button"
        @mousedown.prevent="toggle(m.id)"
        @mouseenter="hoverOpen(m.id)"
      >
        {{ m.label }}
      </button>

      <div v-if="openId === m.id" class="dropdown">
        <template v-for="(entry, i) in m.entries" :key="i">
          <div v-if="entry.kind === 'sep'" class="menu-sep"></div>

          <div v-else-if="entry.kind === 'recent'" class="menu-item has-sub">
            <span class="mi-check"></span>
            <span class="mi-label">{{ t('menu.recent') }}</span>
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
                <span class="mi-check"></span>
                <span class="mi-label">{{ basename(f) }}</span>
              </button>
              <div v-if="docs.recentFiles.length === 0" class="menu-item disabled">
                <span class="mi-check"></span>
                <span class="mi-label">{{ t('menu.recentEmpty') }}</span>
              </div>
            </div>
          </div>

          <div v-else-if="entry.kind === 'recentWorkspace'" class="menu-item has-sub">
            <span class="mi-check"></span>
            <span class="mi-label">{{ t('menu.recentWorkspaces') }}</span>
            <span class="mi-arrow">&#x25B8;</span>
            <div class="submenu">
              <button
                v-for="w in docs.recentWorkspaces"
                :key="w"
                class="menu-item ws-recent-item"
                type="button"
                :title="w"
                @click="openRecentWorkspace(w)"
              >
                <span class="mi-check"></span>
                <span class="mi-label">{{ docs.aliasFor(w) ?? basename(w) }}</span>
                <span
                  class="mi-ws-remove"
                  :title="t('menu.recentWorkspaceRemove')"
                  @click.stop="removeRecentWorkspace(w)"
                >&#x2715;</span>
              </button>
              <div v-if="docs.recentWorkspaces.length === 0" class="menu-item disabled">
                <span class="mi-check"></span>
                <span class="mi-label">{{ t('menu.recentWorkspaceEmpty') }}</span>
              </div>
            </div>
          </div>

          <div v-else-if="entry.kind === 'submenu'" class="menu-item has-sub" :class="{ disabled: entry.disabled }">
            <span class="mi-check"></span>
            <span class="mi-label">{{ entry.label }}</span>
            <span class="mi-arrow">&#x25B8;</span>
            <div class="submenu">
              <template v-for="(child, ci) in entry.children ?? []" :key="ci">
                <div v-if="child.kind === 'sep'" class="menu-sep"></div>
                <button
                  v-else
                  class="menu-item"
                  type="button"
                  :disabled="entry.disabled"
                  @click="entry.disabled ? null : (child.action?.(), (openId = null))"
                >
                  <span class="mi-check"></span>
                  <span class="mi-label">{{ child.label }}</span>
                  <span v-if="child.shortcut" class="mi-shortcut">{{ child.shortcut }}</span>
                </button>
              </template>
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
            <span class="mi-check">{{ entry.checkable && entry.checked ? '✓' : '' }}</span>
            <span class="mi-label">{{ entry.label }}</span>
            <span v-if="entry.shortcut" class="mi-shortcut">{{ entry.shortcut }}</span>
          </button>
        </template>
      </div>
    </div>
  </nav>
</template>
