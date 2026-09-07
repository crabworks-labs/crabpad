/** 插件列表状态（P-A）：pluginListResult 写入；管理面板消费。 */

import { defineStore } from 'pinia'
import type { PluginSummaryWire } from '../bridge/protocol'

export const usePlugins = defineStore('plugins', {
  state: () => ({
    /** pluginListResult 回包条目（id 字典序，宿主保证） */
    list: [] as PluginSummaryWire[],
    /** 安装目录（空态指引文案；null = 数据根不可定位） */
    pluginsDir: null as string | null,
    /** PluginHost.init 是否完成（App.vue ready 门控消费） */
    ready: false,
  }),
  actions: {
    setList(list: PluginSummaryWire[], pluginsDir: string | null): void {
      this.list = list
      this.pluginsDir = pluginsDir
    },
    applyEnabled(id: string, enabled: boolean): void {
      const p = this.list.find((x) => x.id === id)
      if (p !== undefined) p.enabled = enabled
    },
    removeLocal(id: string): void {
      this.list = this.list.filter((x) => x.id !== id)
    },
  },
})