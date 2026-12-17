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

import { computed, h, onBeforeUnmount, onMounted, ref } from 'vue'
import type { VNodeChild } from 'vue'
import { sendDiffPick, sendFileOpen, sendRecentFiles, sendRecentWorkspaces, sendWorkspaceOpen, sendWorkspaceOpenPath, sendWorkspaceRemove } from '../bridge/client'
import type { KeyAction } from '../bridge/protocol'
import { AppButton, AppDropdown } from './native'
// naive 的下拉 props 类型与本文件的本地选项 interface（key 必选 + 自定义列）
// 不一致：props 侧按 naive 的 *Impl 回调助手收口，运行时对象仍是本地形状
// （toOptions 产出，回调里窄化回本地类型）。本批之前 vue-tsc 对这四处一直红
// （此前把链式命令的 npm test 退出码误读成了类型检查干净）。
import type { DropdownMixedOption, OnUpdateValueImpl } from 'naive-ui/es/dropdown/src/interface'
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

const emit = defineEmits<{ openSettings: []; openAbout: []; openLicenses: []; print: []; openMeeting: [] }>()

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

/** 指针离开菜单区即收起（原生桌面菜单语义）。宿主派发 mouseenter/mouseleave。
 *
 * **必须带宽限期，不能即时收**：下拉面板锚在**标题钮**底缘 + naive 的 space，
 * 而 nav 铺满整条标题栏（比钮高），于是「nav 底缘」与「面板顶缘」之间有一条
 * 谁都不属于的死带（实测 150% DPI 下约 5 物理 px）。真鼠标往下走必然先采样到
 * 它——那一刻命中的是标签栏，nav 收到 `mouseleave`，即时收起 = 菜单「一移就
 * 消失」，永远点不到任何项。截图档的指针是**跳变**的（直接落在面板行上），
 * 所以这条只在活窗口成立，闸门必须显式走「标题 → 死带 → 面板」三跳才证得了。
 * 面板是 nav 的后代（`:to="false"`），指针进入面板会再次触发 nav 的
 * `mouseenter` ⇒ 取消收起。计时器走宿主 §6.17.6 的真 `setTimeout` 通道
 * （活窗口每帧泵、截图档由闸门前跳虚拟时钟）。 */
const CLOSE_GRACE_MS = 260
let closeTimer: ReturnType<typeof setTimeout> | null = null

function cancelClose(): void {
  if (closeTimer !== null) {
    clearTimeout(closeTimer)
    closeTimer = null
  }
}

function scheduleClose(): void {
  cancelClose()
  closeTimer = setTimeout(() => {
    closeTimer = null
    openedByHover.value = false
    openId.value = null
  }, CLOSE_GRACE_MS)
}

/** 显式收起（选中项、点标题再按、快捷键）——即时，且要清掉待收的定时器，
 * 否则上一轮的宽限会把刚打开的菜单收掉。 */
function closeMenu(): void {
  cancelClose()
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
      { kind: 'item', label: t('menu.licenses'), action: () => emit('openLicenses') },
    ],
  },
])

/** naive NDropdown 的选项形状。`MenuEntry` 是菜单模型（六组共用、i18n 与
 * 禁用条件都长在它上面），本文件只做一次映射：
 *  - `sep` → `type:'divider'`（naive 自绘 1px 分隔线）
 *  - `checkable/checked` → `renderIcon` 出 ✓（naive 无内建勾选列）
 *  - `shortcut` → `renderLabel` 里的右对齐列（naive 无快捷键列，且本版本
 *    NDropdown **没有** `renderSuffix`——suffix 格只放子菜单箭头）
 *  - `recent`/`recentWorkspace`/`submenu` → `children`（naive 自管子菜单浮层）
 * `key` 全树唯一（treemate 以 key 求路径，重复 key 会让 pendingKeyPath 串台）。 */
interface DropdownOption {
  key: string
  label?: string
  type?: 'divider'
  disabled?: boolean
  shortcut?: string
  checked?: boolean
  action?: () => void
  /** 最近工作区行的「仅删记录」目标路径（非空 ⇒ 行尾出 ✕） */
  removePath?: string
  children?: DropdownOption[]
}

function toOptions(entries: MenuEntry[], prefix: string): DropdownOption[] {
  const out: DropdownOption[] = []
  entries.forEach((entry, i) => {
    const key = `${prefix}-${i}`
    if (entry.kind === 'sep') {
      out.push({ key, type: 'divider' })
    } else if (entry.kind === 'recent') {
      out.push({ key, label: t('menu.recent'), children: recentFileOptions(key) })
    } else if (entry.kind === 'recentWorkspace') {
      out.push({ key, label: t('menu.recentWorkspaces'), children: recentWorkspaceOptions(key) })
    } else if (entry.kind === 'submenu') {
      // 父项禁用时子项也标禁用：naive 的父项 `disabled` 直接吃掉 hover（子菜单
      // 永不展开），但 treemate 仍按子项 `disabled` 决定行内禁用态，两边都给
      out.push({
        key,
        label: entry.label,
        disabled: entry.disabled,
        children: toOptions(entry.children ?? [], key).map((child) =>
          entry.disabled ? { ...child, disabled: true } : child
        ),
      })
    } else {
      out.push({
        key,
        label: entry.label,
        disabled: entry.disabled,
        shortcut: entry.shortcut,
        checked: entry.checkable === true && entry.checked === true,
        action: entry.action,
      })
    }
  })
  return out
}

/** 最近文件子菜单（展开「文件」菜单时已发 sendRecentFiles，回包写 store ⇒ 本
 * computed 重算）。空表留一条禁用占位，避免子菜单点开是空白（旧内联实现同口径）。 */
function recentFileOptions(key: string): DropdownOption[] {
  if (docs.recentFiles.length === 0) {
    return [{ key: `${key}-empty`, label: t('menu.recentEmpty'), disabled: true }]
  }
  return docs.recentFiles.map((f, i) => ({
    key: `${key}-f${i}`,
    label: basename(f),
    action: () => sendFileOpen(f),
  }))
}

function recentWorkspaceOptions(key: string): DropdownOption[] {
  if (docs.recentWorkspaces.length === 0) {
    return [{ key: `${key}-empty`, label: t('menu.recentWorkspaceEmpty'), disabled: true }]
  }
  return docs.recentWorkspaces.map((w, i) => ({
    key: `${key}-w${i}`,
    label: docs.aliasFor(w) ?? basename(w),
    removePath: w,
    action: () => sendWorkspaceOpenPath(w),
  }))
}

/** 六个菜单的选项树（与 `menus` 同序）。本地形状与 naive 联合的差别只在
 * `type?: 'divider'` 这个**可选**判别式——TS 证不了分支归属（运行时 naive 按
 * 字段判定，形状实兼容），此处显式收窄；回调侧再窄化回本地类型。 */
const dropdownOptions = computed<DropdownMixedOption[][]>(() =>
  menus.value.map((m) => toOptions(m.entries, m.id)) as unknown as DropdownMixedOption[][]
)

/** 条目文案：快捷键/删记录 ✕ 都是「naive 没有的列」，用 renderLabel 补，
 * 容器 `.mi-row` 与两个子 span 的样式在 chrome 层（styles.css） */
function renderMenuLabel(option: DropdownMixedOption): VNodeChild {
  const option2 = option as DropdownOption
  const label = option2.label ?? ''
  if (!option2.shortcut && !option2.removePath) return label
  const children = [h('span', { class: 'mi-label' }, label)]
  if (option2.removePath) {
    const path = option2.removePath
    children.push(
      h(
        'span',
        {
          class: 'mi-ws-remove',
          title: t('menu.recentWorkspaceRemove'),
          onClick: (ev: MouseEvent) => {
            ev.stopPropagation()
            removeRecentWorkspace(path)
          },
        },
        '✕'
      )
    )
  }
  if (option2.shortcut) {
    children.push(h('span', { class: 'mi-shortcut' }, option2.shortcut))
  }
  return h('span', { class: 'mi-row' }, children)
}

function renderMenuIcon(option: DropdownMixedOption): VNodeChild {
  return (option as DropdownOption).checked ? h('span', { class: 'mi-tick' }, '✓') : null
}

/** 选中叶子项：跑动作 + 收起。子菜单父项不会走到这里（naive 只在无子且未禁用
 * 时回调），分隔线同理。 */
const onMenuSelect: OnUpdateValueImpl = (_key, option) => {
  ;(option as DropdownOption).action?.()
  closeMenu()
}

/** 当前下拉是否由悬停打开：悬停开→首次按下不收（否则真鼠标移入的
 * mousemove 先 hoverOpen、随后的 mousedown toggle 立即收起，首击永远无效）。 */
const openedByHover = ref(false)

function open(id: string): void {
  cancelClose()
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
  cancelClose()
  document.removeEventListener('mousedown', onDocMousedown)
  document.removeEventListener('keydown', onDocKeydown)
})
</script>

<template>
  <nav
    ref="root"
    class="menubar"
    @mouseenter="cancelClose"
    @mouseleave="scheduleClose"
  >
    <AppDropdown
      v-for="(m, mi) in menus"
      :key="m.id"
      :show="openId === m.id"
      :options="dropdownOptions[mi]"
      trigger="click"
      placement="bottom-start"
      :animated="false"
      :to="false"
      :render-label="renderMenuLabel"
      :render-icon="renderMenuIcon"
      :on-select="onMenuSelect"
    >
      <!-- `menu-title` 既是宿主闸门的钩子类，也**必须**带类：naive 的 `text` 变体
           不给自己任何盒度量（`--n-padding`/`--n-height`/`--n-border-radius` 全打
           `initial`），间距与悬停/展开底色由 `styles.css` 的 `.menu-title` 族声明；
           配色三态仍走 naive 的行内 `--n-text-color*`，chrome 层不碰。 -->
      <AppButton
        class="menu-title"
        text
        :pressed="openId === m.id"
        @mousedown.prevent="toggle(m.id)"
        @mouseenter="hoverOpen(m.id)"
      >
        {{ m.label }}
      </AppButton>
    </AppDropdown>
  </nav>
</template>
