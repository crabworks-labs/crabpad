/** 编辑器设置（settingsLoaded 的 editor 子树镜像；默认 fontSize 13 / lineHeight 1.5 倍） */

import { defineStore } from 'pinia'
import type { EditorSettings } from '../bridge/protocol'

export const useSettings = defineStore('settings', {
  state: () => ({
    editor: { fontSize: 13, lineHeight: 1.5 } as Required<EditorSettings>,
  }),
  getters: {
    fontSize(state): number {
      return state.editor.fontSize
    },
    lineHeight(state): number {
      return state.editor.lineHeight
    },
  },
  actions: {
    /** 合并宿主下发的 editor 子树（仅认数值字段，防脏数据） */
    applyEditor(patch: EditorSettings): void {
      const next: Required<EditorSettings> = { ...this.editor }
      if (typeof patch.fontSize === 'number') next.fontSize = patch.fontSize
      if (typeof patch.lineHeight === 'number') next.lineHeight = patch.lineHeight
      this.editor = next
    },
  },
})
