<script setup lang="ts">
/** 菜单栏（P2 Task 1 → 2026-10-28 原生化）：文件/编辑/视图/运行/工具/帮助六组下拉。
 *
 * 组件面全部吃 naive：标题 = `AppButton text`，下拉 = `AppDropdown`（NDropdown，
 * 选项树由本文件的 `MenuEntry` 模型映射而来），子菜单 = naive 自己的
 * `right-start` 浮层（悬停 300ms 延时经宿主定时器通道驱动）。
 *
 * 三条**不可回退**的接法（各自对应一次真机故障）：
 *  - `:to="false"`：浮层留在 nav 的后代里。teleport 到 body 会让指针移入面板时
 *    nav 收到 `mouseleave` → 菜单「一点就闪掉」；同时 vueuc `zindexable` 给面板
 *    写行内 `z-index`，留在树里才能被宿主的 `stacks_above` 提到会议层之上
 *    （否则「会议模式下菜单在会议模式下面」）。
 *  - `:animated="false"`：NoopTransition 下 `Transition.onEnter` 永不推进，
 *    浮层停在「已挂载未定位」中间态（见 §6.7 血训 ④）。代价是子菜单延时
 *    从 0 变成 naive 的 300ms `window.setTimeout`——由宿主每帧 pump 驱动。
 *  - `:show="openId === m.id"`：受控展开。naive 内部 `uncontrolledShowRef`
 *    因此被忽略，开/收只由本文件的 `openId` 决定（悬停切换语义要跨六个
 *    Dropdown 共享一个状态，naive 没有这个概念）。
 *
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

import { computed } from 'vue'
import { sendDiffPick, sendFileOpen, sendRecentFiles, sendRecentWorkspaces, sendWorkspaceOpen, sendWorkspaceOpenPath, sendWorkspaceRemove } from '../bridge/client'
import type { KeyAction } from '../bridge/protocol'
import { AppMenuBar, type SdkMenuGroup, type SdkMenuItem } from 'crabpad-sdk/shell'
import { t, tf } from '../i18n'
import { alertBox } from '../msgbox'
import { executePluginCommand, pluginCommandDefs, pluginThemes } from '../plugins/registry'
import { usePlugins } from '../stores/plugins'
import { basename, useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { useUi } from '../stores/ui'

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

const emit = defineEmits<{ openSettings: []; openAbout: []; openLicenses: []; print: []; openMeeting: [] }>()

const docs = useDocuments()

/** 菜单「退出」：统一走 SDK 窗口关闭通道，触发 App.vue 注册的 onCloseRequested 守卫与会话落盘 */
function exitApp(): void {
  if (window.crabpad?.window) {
    window.crabpad.window.close()
  } else {
    docs.closeAllForExit()
  }
}

const settings = useSettings()
const ui = useUi()
const pluginsStore = usePlugins()

/** 快捷键提示统一取键位表（自定义后菜单提示同步；空串 = 无快捷键则隐藏） */
function hint(action: KeyAction): string | undefined {
  const key = settings.keyFor(action)
  return key === '' ? undefined : key
}

/** 需要可编辑普通标签（P4：行操作/编辑动作禁用条件统一） */
const noEditable = computed(() => {
  const t = docs.activeTab
  return t === null || t.large === true || ui.logViewActive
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
        disabled: !docs.activeTab || ui.logViewActive,
        action: () => docs.saveActive(),
      },
      {
        kind: 'item',
        label: t('menu.saveAs'),
        shortcut: hint('saveAs'),
        disabled: !docs.activeTab || ui.logViewActive,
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
      { kind: 'item', label: t('menu.exit'), action: () => exitApp() },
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
      { kind: 'item', label: t('menu.licenses'), action: () => emit('openLicenses') },
    ],
  },
])

/** 将业务菜单模型映射为 SDK AppMenuBar 的通用数据结构（下拉状态机、260ms 宽限期、
 * Esc/外点关闭、naive NDropdown 渲染全部交由 crabpad-sdk/shell 的 AppMenuBar 承载）。 */
function toSdkItems(entries: MenuEntry[], prefix: string): SdkMenuItem[] {
  return entries.map((entry, i): SdkMenuItem => {
    const id = `${prefix}-${i}`
    if (entry.kind === 'sep') {
      return { id, kind: 'separator' }
    }
    if (entry.kind === 'recent') {
      return { id, kind: 'submenu', label: t('menu.recent'), children: recentFileItems(id) }
    }
    if (entry.kind === 'recentWorkspace') {
      return { id, kind: 'submenu', label: t('menu.recentWorkspaces'), children: recentWorkspaceItems(id) }
    }
    if (entry.kind === 'submenu') {
      return {
        id,
        kind: 'submenu',
        label: entry.label,
        disabled: entry.disabled,
        children: toSdkItems(entry.children ?? [], id),
      }
    }
    return {
      id,
      kind: 'item',
      label: entry.label,
      disabled: entry.disabled,
      shortcut: entry.shortcut,
      checked: entry.checkable === true && entry.checked === true,
      action: entry.action,
    }
  })
}

/** 最近文件子菜单（展开「文件」菜单时已发 sendRecentFiles，回包写 store ⇒ 本 computed 重算）。 */
function recentFileItems(key: string): SdkMenuItem[] {
  if (docs.recentFiles.length === 0) {
    return [{ id: `${key}-empty`, label: t('menu.recentEmpty'), disabled: true }]
  }
  return docs.recentFiles.map((f, i) => ({
    id: `${key}-f${i}`,
    label: basename(f),
    action: () => sendFileOpen(f),
  }))
}

function recentWorkspaceItems(key: string): SdkMenuItem[] {
  if (docs.recentWorkspaces.length === 0) {
    return [{ id: `${key}-empty`, label: t('menu.recentWorkspaceEmpty'), disabled: true }]
  }
  return docs.recentWorkspaces.map((w, i) => ({
    id: `${key}-w${i}`,
    label: docs.aliasFor(w) ?? basename(w),
    trailingAction: {
      icon: '✕',
      title: t('menu.recentWorkspaceRemove'),
      onClick: () => sendWorkspaceRemove(w),
    },
    action: () => sendWorkspaceOpenPath(w),
  }))
}

const sdkMenus = computed<SdkMenuGroup[]>(() =>
  menus.value.map((m) => ({
    id: m.id,
    label: m.label,
    items: toSdkItems(m.entries, m.id),
  })),
)

function onOpenChange(id: string | null): void {
  // 展开文件菜单时刷新最近文件/工作区（宿主回包后响应式更新）
  if (id === 'file') {
    sendRecentFiles()
    sendRecentWorkspaces()
  }
}
</script>

<template>
  <AppMenuBar
    :menus="sdkMenus"
    hover-open-on-enter
    bar-class="menubar"
    button-class="menu-title"
    row-class="mi-row"
    label-class="mi-label"
    shortcut-class="mi-shortcut"
    tick-class="mi-tick"
    trailing-class="mi-ws-remove"
    @open-change="onOpenChange"
  />
</template>
