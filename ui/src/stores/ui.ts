/** 轻量 UI 状态：光标位置（EditorHost 采集 → StatusBar 消费）
 * + 设置面板开关（菜单「设置」/ 快捷键 Ctrl+, → App.vue 消费，P2 Task 5）
 * + 多条件查找面板开关/聚焦请求（P2 Task 6：Ctrl+F 捕获期拦截 → App.vue 消费）
 * + Markdown 预览开关与滚动同步比例（P3：Ctrl+Shift+V → App.vue 分屏；EditorHost
 *   节流写入 previewScrollRatio → PreviewPane 消费）
 * + P4：同文件双视图分屏（splitView → EditorHost 第二编辑器）/ 工作区侧栏
 * （workspaceRoot + workspaceVisible → WorkspacePane）/ 跨文件查找面板
 * （searchFilesVisible → SearchInFilesPanel）/ 运行命令对话框（runDialogVisible）
 * / 编辑器右键菜单（contextMenu → ContextMenu.vue，P4 接管编辑器内置菜单）
 * / 工作区别名对话框（workspaceAliasOpen → WorkspaceAliasDialog，目标 = workspaceRoot）。 */

import { defineStore } from 'pinia'
import { useMeeting } from '../meeting/store'

export const useUi = defineStore('ui', {
  state: () => ({
    line: 1,
    column: 1,
    settingsOpen: false,
    /** 多条件查找面板可见性（App.vue 的 Transition v-if 消费） */
    findPanelVisible: false,
    /** 面板聚焦请求计数（面板已开时再次唤起/Ctrl+F 焦点在面板内 → 聚焦首条件输入） */
    findFocusTick: 0,
    /** Markdown 预览开关（仅当前标签为 Markdown 时生效——分屏条件在 App.vue） */
    previewVisible: false,
    /** 日志组只保存 UI 选择顺序；内容、文件状态与行索引均在 Rust。 */
    logPaths: [] as string[],
    logViewActive: false,
    logSearchFocusTick: 0,
    /** 编辑器 → 预览滚动同步载荷：行序比值（可视首行/总行数，0-1）+ 递增序号
     * （同值不触发 watch）。EditorHost RAF 节流写入；PreviewPane 按块级锚点映射
     * 消费（旧「像素比例」方案在两端高度分布差异大时乒乓拉扯致滚动卡顿，已废弃） */
    previewEditorSync: null as { seq: number; lineRatio: number } | null,
    /** 预览全屏（应用内独占：预览占满编辑区、编辑器隐藏；Esc/工具条/视图菜单退出。
     * 非系统级 Fullscreen API） */
    previewFullscreen: false,
    /** P4 同文件双视图分屏开关（EditorHost 副编辑器实例随此创建/销毁） */
    splitView: false,
    /** P4 同文件双视图分栏比例（0.2-0.8；拖柄拖动写入，会话内不持久化） */
    splitRatio: 0.5,
    /** P4 工作区根目录（null = 未打开工作区；workspaceRoot 回包写入） */
    workspaceRoot: null as string | null,
    /** P4 工作区侧栏可见性 */
    workspaceVisible: false,
    /** P4 跨文件查找面板可见性（Ctrl+Shift+F / 编辑菜单） */
    searchFilesVisible: false,
    /** P4 跨文件查找面板聚焦请求计数（面板打开/再次唤起时聚焦查找输入） */
    searchFilesFocusTick: 0,
    /** P4 运行命令对话框可见性 */
    runDialogVisible: false,
    /** 工作区别名对话框可见性（目标 = workspaceRoot；Task 6 ⚙ 按钮接线 openWorkspaceAlias） */
    workspaceAliasOpen: false,
    /** 关于对话框可见性（帮助菜单「关于 CrabPad」） */
    aboutOpen: false,
    /** 第三方许可对话框可见性（帮助菜单「第三方许可」） */
    licensesOpen: false,
    /** 会议模式全屏工作台可见性（工具菜单「会议纪要…」；最小化防丢：隐藏期间
     * 宿主管线自治继续，状态栏内置项可回到工作台） */
    meetingModeVisible: false,
    /** P4 右键菜单：显示位置 + 种类（viewport 坐标；null = 关闭，ContextMenu.vue 消费）。
     * editor = 编辑器右键（EditorHost 驱动）；tab = 标签右键（TabBar 驱动，tabId 定位
     * 目标标签——菜单存续期间标签开关会使索引失效，按 id 重查） */
    contextMenu: null as
      | { x: number; y: number; kind: 'editor' }
      | { x: number; y: number; kind: 'tab'; tabId: number }
      | null,
  }),
  actions: {
    setCursor(line: number, column: number): void {
      this.line = line
      this.column = column
    },
    openSettings(): void {
      this.settingsOpen = true
    },
    /** P4 编辑器右键：EditorHost 容器 contextmenu 事件驱动（x/y 为视口坐标） */
    openContextMenu(x: number, y: number): void {
      this.contextMenu = { x, y, kind: 'editor' }
    },
    /** 标签右键：TabBar 的 tab contextmenu 事件驱动（tabId 定位目标标签） */
    openTabContextMenu(x: number, y: number, tabId: number): void {
      this.contextMenu = { x, y, kind: 'tab', tabId }
    },
    /** P4 编辑器右键：点击菜单项/外部/Esc 后关闭 */
    closeContextMenu(): void {
      this.contextMenu = null
    },
    /** Ctrl+F：开 ↔ 关切换（焦点在面板内时由调用方改走 focusFindPanel） */
    toggleFindPanel(): void {
      if (this.logViewActive) { this.logSearchFocusTick++; return }
      this.findPanelVisible = !this.findPanelVisible
    },
    /** 菜单「查找」/面板已开时唤起：确保可见并请求聚焦首条件输入 */
    openFindPanel(): void {
      if (this.logViewActive) { this.logSearchFocusTick++; return }
      this.findPanelVisible = true
      this.findFocusTick += 1
    },
    /** 焦点已在面板内再按 Ctrl+F：仅聚焦首条件输入，不关闭 */
    focusFindPanel(): void {
      if (this.logViewActive) { this.logSearchFocusTick++; return }
      this.findFocusTick += 1
    },
    /** 视图菜单「Markdown 预览」/ Ctrl+Shift+V：开 ↔ 关（App.vue 据此分屏） */
    togglePreview(): void {
      this.previewVisible = !this.previewVisible
      if (!this.previewVisible) this.previewFullscreen = false
    },
    /** 预览全屏：开 ↔ 关（预览未开先开预览；编辑器隐藏由 App.vue class 消费） */
    togglePreviewFullscreen(): void {
      if (!this.previewVisible) this.previewVisible = true
      this.previewFullscreen = !this.previewFullscreen
    },
    /** 退出预览全屏（Esc / 预览工具条按钮） */
    exitPreviewFullscreen(): void {
      this.previewFullscreen = false
    },
    /** P4 视图菜单「分屏对照」：开 ↔ 关（EditorHost 副编辑器） */
    toggleSplitView(): void {
      this.splitView = !this.splitView
    },
    /** P4 跨文件查找面板：开 ↔ 关 */
    toggleSearchFiles(): void {
      if (this.logViewActive) { this.logSearchFocusTick++; return }
      this.searchFilesVisible = !this.searchFilesVisible
    },
    /** P4 编辑菜单/快捷键唤起跨文件查找：确保可见并聚焦输入 */
    openSearchFiles(): void {
      if (this.logViewActive) { this.logSearchFocusTick++; return }
      this.searchFilesVisible = true
      this.searchFilesFocusTick += 1
    },
    /** P4 运行菜单「运行命令…」 */
    openRunDialog(): void {
      this.runDialogVisible = true
    },
    /** 工作区别名对话框：针对当前工作区（Task 6 WorkspacePane 头部 ⚙ 触发） */
    openWorkspaceAlias(): void {
      this.workspaceAliasOpen = true
    },
    /** 别名对话框关闭（取消/保存/恢复默认共用） */
    closeWorkspaceAlias(): void {
      this.workspaceAliasOpen = false
    },
    /** 帮助菜单「关于 CrabPad」 */
    openAbout(): void {
      this.aboutOpen = true
    },
    /** 帮助菜单「第三方许可」 */
    openLicenses(): void {
      this.licensesOpen = true
    },
    /** 工具菜单「会议纪要…」：进入会议模式（本地 ASR 子进程随模式拉起；
     * 最小化状态复位） */
    openMeetingMode(): void {
      useMeeting().openMode()
      useMeeting().minimized = false
      this.meetingModeVisible = true
    },
    /** 工作台隐藏（退出模式/最小化共用；会议状态由 meeting store 自持） */
    closeMeetingMode(): void {
      this.meetingModeVisible = false
    },
  },
})
