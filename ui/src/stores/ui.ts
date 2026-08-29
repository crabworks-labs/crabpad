/** 轻量 UI 状态：光标位置（EditorHost 采集 → StatusBar 消费）
 * + 设置面板开关（菜单「设置…」/ 快捷键 Ctrl+, → App.vue 消费，P2 Task 5）。 */

import { defineStore } from 'pinia'

export const useUi = defineStore('ui', {
  state: () => ({ line: 1, column: 1, settingsOpen: false }),
  actions: {
    setCursor(line: number, column: number): void {
      this.line = line
      this.column = column
    },
    openSettings(): void {
      this.settingsOpen = true
    },
  },
})
