/** 轻量 UI 状态：光标位置（EditorHost 采集 → StatusBar 消费）
 * + 设置面板开关（菜单「设置…」/ 快捷键 Ctrl+, → App.vue 消费，P2 Task 5）
 * + 多条件查找面板开关/聚焦请求（P2 Task 6：Ctrl+F 捕获期拦截 → App.vue 消费）
 * + Markdown 预览开关与滚动同步比例（P3：Ctrl+Shift+V → App.vue 分屏；EditorHost
 *   节流写入 previewScrollRatio → PreviewPane 消费）。 */

import { defineStore } from 'pinia'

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
    /** 编辑器 → 预览的滚动比例（0-1；EditorHost 节流写入，PreviewPane 反向消费） */
    previewScrollRatio: 0,
  }),
  actions: {
    setCursor(line: number, column: number): void {
      this.line = line
      this.column = column
    },
    openSettings(): void {
      this.settingsOpen = true
    },
    /** Ctrl+F：开 ↔ 关切换（焦点在面板内时由调用方改走 focusFindPanel） */
    toggleFindPanel(): void {
      this.findPanelVisible = !this.findPanelVisible
    },
    /** 菜单「查找…」/面板已开时唤起：确保可见并请求聚焦首条件输入 */
    openFindPanel(): void {
      this.findPanelVisible = true
      this.findFocusTick += 1
    },
    /** 焦点已在面板内再按 Ctrl+F：仅聚焦首条件输入，不关闭 */
    focusFindPanel(): void {
      this.findFocusTick += 1
    },
    /** 视图菜单「Markdown 预览」/ Ctrl+Shift+V：开 ↔ 关（App.vue 据此分屏） */
    togglePreview(): void {
      this.previewVisible = !this.previewVisible
    },
  },
})
