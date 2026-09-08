/**
 * PluginHost 装载编排（P-A）：
 * 1. sendPluginList → 等回包（2s 超时 = 空列表放行，防宿主旧版本不 ready）；
 * 2. 过滤：error 非空 / enabled=false / manifest 形态非法的跳过；
 * 3. 静态贡献合并（不执行插件代码，registry.mergeStaticContributions）；
 * 4. 有 entry（缺省 main.js）的插件逐个 injectUmdScript → CrabPadPlugin.activate(ctx)，
 *    单插件失败隔离（静态贡献保留，动态部分失效，console.error + 状态保留 error 字段）。
 * 装载顺序 = 回包顺序（宿主已按 id 字典序）——冲突仲裁「先到先得」的稳定序。
 */

import { onHostMessage, send, sendFileOpen, sendPluginList } from '../bridge/client'
import { hostFormat } from '../bridge/formatRpc'
import type { ClientMessage, HostMessage, PluginListResultMessage, FormatAction, FormatKind } from '../bridge/protocol'
import { loadMonaco, registerMonarchObject } from '../monaco'
import { injectUmdScript } from '../scriptInject'
import { useDocuments } from '../stores/documents'
import { useSettings } from '../stores/settings'
import { usePlugins } from '../stores/plugins'
import { registerCommandHandler, mergeStaticContributions, executePluginCommand, addPreviewRenderer, addStatusItem, loadPluginTheme, registerSniffer } from './registry'
import { parsePluginManifest, type CrabPadPluginGlobal, type PluginContext } from './types'

/** 插件静态资源根（相对 document.baseURI：release = https://app.local/plugins/，
 *  dev = Vite 5173 public/plugins——系统插件 dev 可用；外部插件 dev 404 已知限制） */
const pluginsBase = new URL('plugins/', document.baseURI).href

/** 全局导出名（main.js 挂 window.CrabPadPlugin） */
declare global {
  interface Window {
    CrabPadPlugin?: CrabPadPluginGlobal
  }
}

let initPromise: Promise<void> | null = null

/** 幂等初始化（App.vue onMounted 调用；ready 门控 await 本函数） */
export function initPlugins(): Promise<void> {
  if (initPromise === null) initPromise = doInit()
  return initPromise
}

async function doInit(): Promise<void> {
  const store = usePlugins()
  const list = await requestPluginList()
  store.setList(list.plugins, list.pluginsDir)
  for (const summary of list.plugins) {
    if (summary.error !== null || !summary.enabled) continue
    const manifest = parsePluginManifest(summary.manifest)
    if (manifest === null) continue
    const rootUrl = `${pluginsBase}${summary.id}/`
    // 静态贡献先行（无代码执行）
    mergeStaticContributions(summary.id, manifest, rootUrl)
    // P-C-2 主题声明装载（chrome CSS 变量覆盖层；失败告警不阻断）
    for (const th of manifest.contributes?.themes ?? []) {
      void loadPluginTheme(summary.id, rootUrl, th)
    }
    // 动态装载（entry 缺省 'main.js'；null = 纯静态插件跳过代码装载；404 = 静态贡献照常生效）
    const entry = manifest.entry
    if (entry === null) continue
    const entryPath = entry ?? 'main.js'
    try {
      await injectUmdScript(new URL(entryPath, rootUrl).href)
      const plugin = window.CrabPadPlugin
      if (plugin === undefined || typeof plugin.activate !== 'function') {
        throw new Error('main.js 未导出 window.CrabPadPlugin.activate')
      }
      // 每插件独立 ctx；执行完摘除全局（防后装插件覆盖先装的全局导出）
      plugin.activate(makeContext(summary.id, rootUrl))
      delete window.CrabPadPlugin
    } catch (err) {
      console.error(`[plugins] ${summary.id} 动态装载失败（静态贡献保留）`, err)
    }
  }
  store.ready = true
}

/** pluginList 请求 + 回包等待；2s 超时 = 空列表；消息层已白名单校验 */
function requestPluginList(): Promise<PluginListResultMessage> {
  // 无宿主（纯浏览器 dev）：不发送也收不到回包，立即以空列表落定，否则 initPlugins
  // 会卡满 2s 超时才放行（ready 门控被拖延）
  if (window.chrome?.webview === undefined) {
    return Promise.resolve({ t: 'pluginListResult', plugins: [], pluginsDir: null })
  }
  return new Promise((resolve) => {
    const timer = window.setTimeout(() => {
      off()
      resolve({ t: 'pluginListResult', plugins: [], pluginsDir: null })
    }, 2000)
    const off = onHostMessage((msg: HostMessage) => {
      if (msg.t !== 'pluginListResult') return
      window.clearTimeout(timer)
      off()
      resolve(msg)
    })
    sendPluginList()
  })
}

/** PluginContext 工厂：受控 API 面（P-B/P-C 分期扩充命名空间） */
function makeContext(pluginId: string, rootUrl: string): PluginContext {
  return {
    plugin: { id: pluginId, rootUrl },
    commands: {
      register: (id: string, handler: (args?: unknown) => unknown): void => {
        // 插件命令 id 前缀约束：handler 注册限定「插件id.」前缀命令，防越权覆盖他插件
        if (!id.startsWith(`${pluginId}.`)) {
          console.warn(`[plugins] ${pluginId} 试图注册非本插件前缀命令 ${id}，忽略`)
          return
        }
        registerCommandHandler(id, handler)
      },
      execute: (id: string, args?: unknown): Promise<unknown> => {
        return executePluginCommand(id, args)
      },
    },
    languages: {
      registerMonarch: (langId: string, monarch: { conf?: unknown; language?: unknown }): void => {
        // 运行时补注册：直接给内核填 Monarch 形态（经 registry 排队机制）
        registerMonarchObject(langId, monarch)
      },
      registerSniffer: (langId: string, test: (text: string) => boolean): void => {
        registerSniffer(langId, test)
      },
    },
    documents: {
      active: (): { path: string | null; language: string } | null => {
        const docs = useDocuments()
        const tab = docs.activeTab
        if (tab === null) return null
        return { path: tab.path, language: tab.model.getLanguageId() }
      },
      getText: (): string | null => {
        const docs = useDocuments()
        const tab = docs.activeTab
        return tab === null ? null : tab.model.getValue()
      },
      getSelection: (): string | null => {
        const docs = useDocuments()
        const editor = docs.editor
        const sel = editor?.getSelection()
        if (editor === null || editor === undefined || sel === null || sel === undefined || sel.isEmpty()) return null
        return editor.getModel()?.getValueInRange(sel) ?? null
      },
      replaceSelection: (text: string): boolean => {
        const docs = useDocuments()
        const editor = docs.editor
        const sel = editor?.getSelection()
        if (editor === null || editor === undefined || sel === null || sel === undefined || sel.isEmpty()) return false
        return editor.executeEdits('plugin', [{ range: sel, text }])
      },
      setText: (text: string): boolean => {
        const docs = useDocuments()
        const tab = docs.activeTab
        if (tab === null) return false
        // pushEditOperations 全文单步替换（undo 一步回退，对齐宿主格式化回写路径）
        const full = {
          startLineNumber: 1, startColumn: 1,
          endLineNumber: tab.model.getLineCount(), endColumn: tab.model.getLineMaxColumn(tab.model.getLineCount()),
        }
        tab.model.pushEditOperations(null, [{ range: full, text }], () => null)
        return true
      },
      openFile: (path: string): void => {
        sendFileOpen(path)
      },
    },
    preview: {
      register: (matcher: string, render: (text: string) => HTMLElement | string): void => {
        addPreviewRenderer(matcher, render)
      },
    },
    ui: {
      statusBarItem: (item: { id: string; text: string; tooltip?: string; onClick?: () => void }): void => {
        addStatusItem(pluginId, item)
      },
    },
    theme: {
      applyTokenColors: (
        themeName: string,
        rules: Array<{ token: string; foreground?: string; background?: string; fontStyle?: string }>,
      ): void => {
        // Monaco token 级配色：公开 API defineTheme + setTheme（base 跟随当前深浅底座；
        // 用户深浅切换后需插件自行重新应用——ctx 契约注释已注明）
        void loadMonaco()
          .then((m) => {
            const base = useSettings().editor.theme === 'dark' ? 'vs-dark' : 'vs'
            m.editor.defineTheme(themeName, { base, inherit: true, rules, colors: {} })
            m.editor.setTheme(themeName)
          })
          .catch(() => undefined)
      },
    },
    host: {
      send: (msg: unknown): void => {
        send(msg as ClientMessage)
      },
      /** 宿主格式化（lang.rs 执行；错误以 resolve.error 携带，不 reject） */
      format: (format: string, action: string, text: string): Promise<{ text: string; error?: string }> => {
        return hostFormat(format as FormatKind, action as FormatAction, text)
      },
      /** UMD 脚本装载（Monaco AMD define 摘除防御；相对 url 以插件根解析） */
      loadScript: (url: string): Promise<void> => {
        return injectUmdScript(new URL(url, rootUrl).href)
      },
    },
    log: {
      log: (...args: unknown[]): void => {
        console.log(`[plugin:${pluginId}]`, ...args)
      },
    },
  }
}