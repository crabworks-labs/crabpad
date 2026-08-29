/** 编辑器设置（settingsLoaded 的 editor 子树镜像；默认 fontSize 13 / lineHeight 1.5 /
 * autosave 开启、间隔 8 秒——P2 Task 3 起生效） */

import { defineStore } from 'pinia'
import type { AutosaveSettings, EditorSettings } from '../bridge/protocol'

function isAutosave(v: unknown): v is AutosaveSettings {
  return (
    typeof v === 'object' && v !== null
    && typeof (v as AutosaveSettings).enabled === 'boolean'
    && typeof (v as AutosaveSettings).intervalSec === 'number'
  )
}

export const useSettings = defineStore('settings', {
  state: () => ({
    editor: {
      fontSize: 13,
      lineHeight: 1.5,
      autosave: { enabled: true, intervalSec: 8 },
    } as Required<EditorSettings>,
  }),
  getters: {
    fontSize(state): number {
      return state.editor.fontSize
    },
    lineHeight(state): number {
      return state.editor.lineHeight
    },
    autosave(state): AutosaveSettings {
      return state.editor.autosave
    },
  },
  actions: {
    /** 合并宿主下发的 editor 子树（仅认已知字段，防脏数据；缺失字段保持现值） */
    applyEditor(patch: EditorSettings): void {
      const next: Required<EditorSettings> = { ...this.editor }
      if (typeof patch.fontSize === 'number') next.fontSize = patch.fontSize
      if (typeof patch.lineHeight === 'number') next.lineHeight = patch.lineHeight
      if (isAutosave(patch.autosave)) {
        next.autosave = {
          enabled: patch.autosave.enabled,
          intervalSec: Math.max(1, Math.floor(patch.autosave.intervalSec)),
        }
      }
      this.editor = next
    },
  },
})
