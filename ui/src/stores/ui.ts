/** 轻量 UI 状态：光标位置（EditorHost 采集 → StatusBar 消费） */

import { defineStore } from 'pinia'

export const useUi = defineStore('ui', {
  state: () => ({ line: 1, column: 1 }),
  actions: {
    setCursor(line: number, column: number): void {
      this.line = line
      this.column = column
    },
  },
})
