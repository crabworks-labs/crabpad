/**
 * 文档标签页 store：标签数据（含 Monaco model）+ 激活态 + 打开/关闭/保存流转。
 * model 用 markRaw 存储（避免 Vue 代理包裹 Monaco 内部对象）；
 * dirty 由各 model 自身的 onDidChangeContent 精确置位（与激活态解耦）。
 */

import { defineStore } from 'pinia'
import { markRaw } from 'vue'
import { sendFileSave, sendFileSaveAs } from '../bridge/client'
import type { FileOpenedMessage } from '../bridge/protocol'
import { langIdFromPath, loadMonaco } from '../monaco'

export interface DocTab {
  path: string
  /** 打开时的初始文本快照（当前内容以 model 为准） */
  text: string
  encoding: string
  format: string
  dirty: boolean
  model: MonacoTextModel
}

/** 路径 → 文件名（兼容 / 与 \） */
export function basename(path: string): string {
  const i = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'))
  return i >= 0 ? path.slice(i + 1) : path
}

export const useDocuments = defineStore('documents', {
  state: () => ({
    tabs: [] as DocTab[],
    activeIndex: -1,
    /** 另存为发起时记录的原路径（fileSaved 回包据此替换标签路径） */
    saveAsOldPath: null as string | null,
    /** 最近文件（宿主 recentFiles 回包；文件菜单子菜单消费） */
    recentFiles: [] as string[],
  }),
  getters: {
    activeTab(state): DocTab | null {
      return state.activeIndex >= 0 ? state.tabs[state.activeIndex] ?? null : null
    },
  },
  actions: {
    /** fileOpened → 建标签（同路径去重激活）；Monaco 未就绪时先等单例装载 */
    async openFromHost(msg: FileOpenedMessage): Promise<void> {
      const dup = this.tabs.findIndex((t) => t.path === msg.path)
      if (dup >= 0) {
        this.activeIndex = dup
        return
      }
      const monaco = await loadMonaco()
      // 异步等待期间可能已打开同路径（快速重复打开），二次去重防 model URI 冲突
      const dup2 = this.tabs.findIndex((t) => t.path === msg.path)
      if (dup2 >= 0) {
        this.activeIndex = dup2
        return
      }
      const uri = monaco.Uri.parse(`file:///${msg.path.replace(/\\/g, '/')}`)
      const model = monaco.editor.createModel(msg.text, langIdFromPath(msg.path), uri)
      const tab: DocTab = {
        path: msg.path,
        text: msg.text,
        encoding: msg.encoding,
        format: msg.format,
        dirty: false,
        model: markRaw(model),
      }
      // 经 store 代理置 dirty，保证标签栏响应式刷新
      model.onDidChangeContent(() => {
        const t = this.tabs.find((x) => x.model === model)
        if (t) t.dirty = true
      })
      this.tabs.push(tab)
      this.activeIndex = this.tabs.length - 1
    },

    closeTab(i: number): void {
      const tab = this.tabs[i]
      if (!tab) return
      if (tab.dirty && !window.confirm(`「${basename(tab.path)}」尚未保存，确定关闭？`)) return
      if (this.saveAsOldPath === tab.path) this.saveAsOldPath = null
      this.tabs.splice(i, 1) // 先摘标签（EditorHost 的 sync watcher 随即切走 model）
      tab.model.dispose()
      if (this.tabs.length === 0) {
        this.activeIndex = -1
      } else if (i < this.activeIndex) {
        this.activeIndex -= 1
      } else if (i === this.activeIndex) {
        this.activeIndex = Math.min(i, this.tabs.length - 1)
      }
    },

    setActive(i: number): void {
      if (i >= 0 && i < this.tabs.length) this.activeIndex = i
    },

    /** recentFiles 回包 → 刷新文件菜单子菜单数据 */
    setRecentFiles(files: string[]): void {
      this.recentFiles = files
    },

    /** Ctrl+S / 工具栏保存：当前内容 + 原编码写回 */
    saveActive(): void {
      const tab = this.activeTab
      if (!tab) return
      sendFileSave(tab.path, tab.model.getValue(), tab.encoding)
    },

    /** 另存为：fileSaved 回包携带新路径后由 handleFileSaved 替换 */
    saveAsActive(): void {
      const tab = this.activeTab
      if (!tab) return
      this.saveAsOldPath = tab.path
      sendFileSaveAs(tab.model.getValue(), tab.encoding)
    },

    /** fileSaved → 清 dirty；另存为场景替换标签路径（model URI 保持不变，P1 可接受） */
    handleFileSaved(path: string): void {
      if (this.saveAsOldPath !== null) {
        const oldPath = this.saveAsOldPath
        this.saveAsOldPath = null
        const i = this.tabs.findIndex((t) => t.path === oldPath)
        if (i >= 0) {
          this.tabs[i].path = path
          this.tabs[i].dirty = false
          return
        }
      }
      const tab = this.tabs.find((t) => t.path === path)
      if (tab) tab.dirty = false
    },
  },
})
