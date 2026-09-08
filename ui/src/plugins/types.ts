/**
 * 插件清单类型（P-A）：与宿主 plugins.rs 校验规则镜像（宿主已校验，前端二次防御）。
 * manifest 原文为 unknown，经 parsePluginManifest 收拢为本模块类型。
 */

import type { PluginSummaryWire } from '../bridge/protocol'

export type { PluginSummaryWire }

/** plugin.json 清单 */
export interface PluginManifest {
  id: string
  name: string
  /** 名称 i18n 键：显示时优先取翻译，键不存在回退 name（系统插件双语用） */
  nameKey?: string
  version: string
  author?: string
  description?: string
  /** 语义化版本范围（宿主校验：x.y / >=x.y） */
  engines: { crabpad: string }
  /** main.js 相对路径（缺省 'main.js'；null = 纯静态插件跳过代码装载） */
  entry?: string | null
  contributes?: PluginContributes
}

export interface PluginContributes {
  languages?: PluginLanguageContribution[]
  fileIcons?: PluginFileIconContribution[]
  commands?: PluginCommandContribution[]
  previewers?: PluginPreviewerContribution[]
  themes?: PluginThemeContribution[]
}

export interface PluginLanguageContribution {
  id: string
  aliases?: string[]
  extensions: string[]
  /** Monarch JSON 相对路径（{conf, language} 形态；缺省 = 纯映射无高亮） */
  monarch?: string
  /** 指向 commands 里命令 id（formatUnified 分发用，P-B 接线） */
  formatCommand?: string
  /** Monaco worker 格式化模式：always = 全文/选区都走 Monaco 内置 action；
   *  selection = 仅有选区时走 action，无选区走 formatCommand（内置格式插件化） */
  formatMonaco?: 'always' | 'selection'
}

export interface PluginFileIconContribution {
  extension: string
  /** 内置 glyph 名 或 'file:<name>.svg'（插件 icons/ 下自备） */
  glyph: string
  color?: string
}

export interface PluginCommandContribution {
  id: string
  title: string
  menu?: 'format' | 'edit' | 'view' | 'context' | ''
  key?: string
  /** context 菜单可见性：当前标签有效语言 id 匹配才显示（缺省 = 不过滤，全部可见） */
  lang?: string
  /** i18n 键：显示时优先取翻译，键不存在回退 title（系统插件双语用） */
  titleKey?: string
}

export interface PluginPreviewerContribution {
  language: string
  label?: string
}

export interface PluginThemeContribution {
  id: string
  label?: string
  path: string
}

/** 插件 main.js 全局导出形态（UMD） */
export interface CrabPadPluginGlobal {
  activate: (ctx: PluginContext) => void
  deactivate?: () => void
}

/** PluginContext（ctx）——插件受控 API 面（P-A 落骨架，命名空间随分期扩充） */
export interface PluginContext {
  plugin: { id: string; rootUrl: string }
  commands: { register(id: string, handler: (args?: unknown) => unknown): void; execute(id: string, args?: unknown): Promise<unknown> }
  languages: {
    registerMonarch(langId: string, monarch: { conf?: unknown; language?: unknown }): void
    registerSniffer(langId: string, test: (text: string) => boolean): void
  }
  documents: {
    active(): { path: string | null; language: string } | null
    getText(): string | null
    getSelection(): string | null
    replaceSelection(text: string): boolean
    setText(text: string): boolean
    openFile(path: string): void
  }
  /** P-C：预览器渲染函数注册（matcher = 语言 id 或 .ext 形态；渲染可异步——装载库后返回） */
  preview: { register(matcher: string, render: (text: string) => HTMLElement | string | Promise<HTMLElement | string>): void }
  /** P-C：状态栏插件项（同 id 覆盖） */
  ui: { statusBarItem(item: { id: string; text: string; tooltip?: string; onClick?: () => void }): void }
  /** P-C-2：Monaco token 级配色（defineTheme + setTheme；深浅切换后需重新应用） */
  theme: {
    applyTokenColors(
      themeName: string,
      rules: Array<{ token: string; foreground?: string; background?: string; fontStyle?: string }>,
    ): void
  }
  host: {
    send(msg: unknown): void
    /** 宿主 lang.rs 格式化请求（reqId 关联回包；json/sql/markdown/xml）；
     * 错误以 resolve.error 携带（text 为空串），不 reject */
    format(format: string, action: string, text: string): Promise<{ text: string; error?: string }>
    /** UMD 脚本装载（Monaco AMD define 摘除防御；相对 url 以插件根解析） */
    loadScript(url: string): Promise<void>
  }
  log: { log(...args: unknown[]): void }
}

/** manifest 原文 → 类型收拢（二次防御；形态不符返回 null） */
export function parsePluginManifest(raw: unknown): PluginManifest | null {
  if (typeof raw !== 'object' || raw === null) return null
  const o = raw as Record<string, unknown>
  if (typeof o.id !== 'string' || typeof o.name !== 'string' || typeof o.version !== 'string') return null
  if (typeof o.engines !== 'object' || o.engines === null || typeof (o.engines as Record<string, unknown>).crabpad !== 'string') {
    return null
  }
  return raw as PluginManifest
}