/**
 * 插件贡献注册表（P-A，内存态单例）：各消费点唯一事实源（内置格式表已插件化，
 * 注册表 = 语言映射/图标/格式化/预览/嗅探的合并点）。冲突语义：语言 id 撞车
 * langName/monarch 先到先得，extensions 逐个合并（跨插件共存场景，如 svg→xml 与
 * xml 插件）；插件间按合并顺序（host.ts 已按 id 字典序装载）先到先得。
 * P-C：预览器声明/渲染函数（PreviewPane 消费）+ 状态栏插件项（reactive，StatusBar
 * 模板追踪）+ 主题声明（P-C-2 主题消费）。
 */

import { reactive } from 'vue'
import { registerPluginLanguage } from '../editor'
import { t } from '../i18n'
import { matchesBinding } from '../keys'
import type { PluginManifest, PluginCommandContribution } from './types'

/** 扩展名（含点、小写）→ 插件语言 id */
const extLang = new Map<string, string>()
/** 语言 id → 显示名（aliases[0] ?? id） */
const langName = new Map<string, string>()
/** monarch 已注册语言 id（语言 id 撞车先到先得依据） */
const monarchRegistered = new Set<string>()
/** 扩展名（含点、小写）→ 插件图标贡献 */
const extIcon = new Map<string, { glyph: string; color: string; svgUrl?: string }>()
/** 语言 id → 格式化能力（commandId = 插件格式化命令） */
const formatters = new Map<string, { commandId?: string }>()
/** 内容嗅探注册表（保序 Map；装载序 = 遍历序，先命中先得） */
const sniffers = new Map<string, (text: string) => boolean>()
/** 命令 id → handler（main.js activate 注册） */
const commandHandlers = new Map<string, (args?: unknown) => unknown>()
/** 命令 id → 声明（pluginId + def；P-B 菜单消费） */
const commandDefs = new Map<string, { pluginId: string; def: PluginCommandContribution }>()
/** 预览器匹配器（语言 id 或 .ext 形态）→ 渲染函数（P-C：ctx.preview.register 注册；
 *  manifest previewers 声明只提供 label，渲染函数必须由 main.js activate 动态注册；
 *  渲染可异步——装载预览库后返回） */
const previewRenderers = new Map<string, (text: string) => HTMLElement | string | Promise<HTMLElement | string>>()
const previewKinds = new Map<string, 'html' | 'log'>()
/** 插件预览器声明（P-C：label 展示 + previewKind 门控依据；reactive 供 previewKind
 *  消费方响应式刷新） */
const previewerDecls = reactive(new Map<string, { pluginId: string; label: string }>())
/** 状态栏插件项（P-C：reactive 数组供 StatusBar 模板追踪；同 id 后写覆盖） */
export const pluginStatusItems = reactive<
  Array<{ id: string; pluginId: string; text: string; tooltip?: string; onClick?: () => void }>
>([])

/** 扩展名归一化：去空白、小写、补点；空/仅点返回 null 哨兵 */
function normExt(ext: string): string | null {
  const e = ext.trim().toLowerCase()
  if (e === '' || e === '.') return null
  return e.startsWith('.') ? e : `.${e}`
}

/** 组合解析器（注册表唯一事实源；未命中 plaintext 兜底） */
export function langIdFromPath(path: string): string {
  const ext = path.slice(path.lastIndexOf('.') + 1).toLowerCase()
  return extLang.get('.' + ext) ?? 'plaintext'
}

/** 插件语言显示名（documents.ts 状态栏名 fallback 用） */
export function pluginLangName(langId: string): string | undefined {
  return langName.get(langId)
}

/** 插件图标贡献（FileIcon.vue 查询用） */
export function pluginIconByExt(ext: string): { glyph: string; color: string; svgUrl?: string } | undefined {
  const hit = extIcon.get(`.${ext.toLowerCase()}`)
  return hit === undefined ? undefined : { glyph: hit.glyph, color: hit.color, svgUrl: hit.svgUrl }
}

/** 语言 id → 插件格式化能力（P-B formatUnified 分发用） */
export function pluginFormatterForLang(langId: string): { commandId?: string } | undefined {
  return formatters.get(langId)
}

/** 嗅探规则注册（ctx.languages.registerSniffer 落点；同 langId 后写覆盖 test） */
export function registerSniffer(langId: string, test: (text: string) => boolean): void {
  sniffers.set(langId, test)
}

/** 内容嗅探：按装载序遍历注册表（Map 保持插入序），先命中先得；未命中 null */
export function sniffViaRegistry(text: string): string | null {
  if (text.trim() === '') return null
  for (const [langId, test] of sniffers) {
    if (test(text)) return langId
  }
  return null
}

/** 命令显示标题：titleKey 命中返回翻译，键不存在（t 回退 key）时回退 title */
export function commandLabel(def: PluginCommandContribution): string {
  if (def.titleKey !== undefined && t(def.titleKey) !== def.titleKey) return t(def.titleKey)
  return def.title
}

/** 命令声明查询（P-B 菜单/右键消费；含所属插件 id 便于卸载清理与展示） */
export function pluginCommandDef(id: string): { pluginId: string; def: PluginCommandContribution } | undefined {
  return commandDefs.get(id)
}

/** 全部插件命令声明（P-B 右键/菜单消费；遍历已注册的 manifest 贡献） */
export function pluginCommandDefs(): Array<{ id: string; pluginId: string; def: PluginCommandContribution }> {
  return Array.from(commandDefs, ([id, entry]) => ({ id, pluginId: entry.pluginId, def: entry.def }))
}

/** 命令 handler 注册（host.ts ctx.commands.register 落点；同 id 后写覆盖——
 *  声明来自 manifest、回调来自 activate，天然一一对应） */
export function registerCommandHandler(id: string, handler: (args?: unknown) => unknown): void {
  commandHandlers.set(id, handler)
}

/** 命令执行：5s 超时拒绝；handler 抛错冒泡为 rejected promise */
export function executePluginCommand(id: string, args?: unknown): Promise<unknown> {
  const handler = commandHandlers.get(id)
  if (handler === undefined) return Promise.reject(new Error(`命令未注册: ${id}`))
  return Promise.race([
    Promise.resolve().then(() => handler(args)),
    new Promise<never>((_, reject) => {
      window.setTimeout(() => reject(new Error('命令执行超时（5s）')), 5000)
    }),
  ])
}

/**
 * 插件命令快捷键分发（P-B）：事件 → 命中绑定声明的命令 id。
 * 键位冲突语义（spec §六）：commands[].key 撞内置键位表（settings.keys 现值）
 * 的跳过（先到先得是内置）；空 key 不参与。返回 null = 无命中。
 */
export function pluginCommandForEvent(ev: KeyboardEvent, builtinBindings: Iterable<string>): string | null {
  const taken = new Set(builtinBindings)
  for (const { id, def } of pluginCommandDefs()) {
    const key = def.key ?? ''
    if (key === '' || taken.has(key)) continue
    if (matchesBinding(key, ev)) return id
  }
  return null
}

/* ---------- P-C：预览器 + 状态栏插件项 + 主题 ---------- */

/** 插件主题（P-C-2：chrome CSS 变量覆盖层；reactive 供 View 菜单子菜单刷新）。
 *  vars = 主题 JSON 的 {vars}（Record<css-var, value>），选中时注入 style 覆盖 */
export const pluginThemes = reactive<Array<{ id: string; pluginId: string; label: string; vars: Record<string, string> }>>([])

/** 主题 JSON 装载（P-C-2：PluginHost 静态合并期 fetch；失败告警不阻断装载） */
export async function loadPluginTheme(pluginId: string, themeRootUrl: string, decl: { id: string; label?: string; path: string }): Promise<void> {
  if (pluginThemes.some((x) => x.id === decl.id)) {
    console.warn(`[plugins] ${pluginId} 主题 ${decl.id} 已被先载插件注册，忽略`)
    return
  }
  try {
    const res = await fetch(new URL(decl.path, themeRootUrl).href)
    if (!res.ok) throw new Error(`HTTP ${res.status}`)
    const data = (await res.json()) as { vars?: Record<string, string> }
    const vars = data.vars ?? {}
    if (Object.keys(vars).length === 0) throw new Error('主题 JSON 缺少 vars（非空对象）')
    pluginThemes.push({ id: decl.id, pluginId, label: decl.label ?? decl.id, vars })
  } catch (err) {
    console.warn(`[plugins] ${pluginId} 主题 ${decl.id} 装载失败`, err)
  }
}

/** 主题 vars 查询（P-C-2：App.vue watchEffect 消费） */
export function pluginThemeVars(id: string): Record<string, string> | null {
  return pluginThemes.find((x) => x.id === id)?.vars ?? null
}

/**
 * 标签 → 插件预览渲染函数（P-C：previewKind 'plugin' 分支的渲染依据）。
 * 匹配器语义：'.ext' 形态匹配已保存标签的扩展名；其余精确匹配语言 id。
 * 未注册渲染函数（只声明了 previewers 没调 ctx.preview.register）返回 null。
 */
function previewMatches(matcher: string, tab: { path: string | null; languageId: string }): boolean {
  const name = (tab.path ?? '').split(/[\\/]/).pop()?.toLowerCase() ?? ''
  if (matcher === '.log*') {
    return /\.log(?:\..+)?$/.test(name) && !/\.(?:gz|zip|bz2|xz|zst|7z)$/.test(name)
  }
  return matcher.startsWith('.') ? name.endsWith(matcher.toLowerCase()) : matcher === tab.languageId
}

export function pluginPreviewerFor(tab: { path: string | null; languageId: string }): ((text: string) => HTMLElement | string | Promise<HTMLElement | string>) | null {
  for (const [matcher, render] of previewRenderers) {
    if (previewMatches(matcher, tab)) return render
  }
  return null
}

/** 日志插件使用独立原生视图；没有启用/注册的插件不能激活该视图。 */
export function pluginPreviewerKind(tab: { path: string | null; languageId: string }): 'html' | 'log' | null {
  for (const matcher of previewRenderers.keys()) {
    if (previewMatches(matcher, tab)) return previewKinds.get(matcher) ?? 'html'
  }
  return null
}

/** 预览器渲染函数注册（ctx.preview.register 落点；后写覆盖——渲染器天然一对一） */
export function addPreviewRenderer(matcher: string, render: (text: string) => HTMLElement | string | Promise<HTMLElement | string>, kind: 'html' | 'log' = 'html'): void {
  previewRenderers.set(matcher, render)
  previewKinds.set(matcher, kind)
}

/** 状态栏插件项注册（ctx.ui.statusBarItem 落点；同 id 覆盖，跨插件 id 冲突忽略） */
export function addStatusItem(pluginId: string, item: { id: string; text: string; tooltip?: string; onClick?: () => void }): void {
  if (pluginId === '') return
  const i = pluginStatusItems.findIndex((x) => x.id === item.id)
  if (i >= 0) {
    // 同 id：仅同插件可覆盖（跨插件冲突先到先得）
    if (pluginStatusItems[i]?.pluginId === pluginId) pluginStatusItems[i] = { ...item, pluginId }
    return
  }
  pluginStatusItems.push({ ...item, pluginId })
}

/**
 * 静态贡献合并（host.ts 调用；不执行任何插件代码）。
 * 内置冲突忽略 + console.warn（管理面板 warning 由 host.ts 的装载结果负责）；
 * 插件间冲突先到先得（host.ts 按 id 字典序调用保证稳定）。
 */
export function mergeStaticContributions(pluginId: string, manifest: PluginManifest, rootUrl: string): void {
  for (const lang of manifest.contributes?.languages ?? []) {
    // 语言 id 撞车：langName/monarch 先到先得，extensions 逐个合并（svg→xml 与 xml 插件共存）
    if (!langName.has(lang.id)) {
      langName.set(lang.id, lang.aliases?.find((a) => a.length > 0) ?? lang.id)
    }
    for (const ext of lang.extensions) {
      const e = normExt(ext)
      if (e === null) continue
      if (!extLang.has(e)) extLang.set(e, lang.id)
    }
    if (lang.monarch !== undefined && !monarchRegistered.has(lang.id)) {
      monarchRegistered.add(lang.id)
      registerPluginLanguage(lang.id, lang.extensions.map(normExt).filter((e): e is string => e !== null), new URL(lang.monarch, rootUrl).href)
    }
    const cur = formatters.get(lang.id) ?? {}
    if (lang.formatCommand !== undefined) cur.commandId = lang.formatCommand
    if (cur.commandId !== undefined) formatters.set(lang.id, cur)
  }
  for (const ic of manifest.contributes?.fileIcons ?? []) {
    const e = normExt(ic.extension)
    if (e === null) continue
    if (extIcon.has(e)) continue
    const glyph = ic.glyph
    const svgUrl = glyph.startsWith('file:') ? new URL(glyph.slice(5), rootUrl).href : undefined
    extIcon.set(e, { glyph, color: ic.color ?? '#6d8086', svgUrl })
  }
  for (const c of manifest.contributes?.commands ?? []) {
    if (!commandDefs.has(c.id)) commandDefs.set(c.id, { pluginId, def: c })
  }
  for (const pv of manifest.contributes?.previewers ?? []) {
    if (previewerDecls.has(pv.language)) {
      console.warn(`[plugins] ${pluginId} 预览器 ${pv.language} 已被先载插件注册，忽略`)
      continue
    }
    previewerDecls.set(pv.language, { pluginId, label: pv.label ?? pv.language })
  }
}

/** 注册表清空（单测/重复 init 防御） */
export function clearPluginRegistry(): void {
  extLang.clear()
  langName.clear()
  monarchRegistered.clear()
  extIcon.clear()
  formatters.clear()
  sniffers.clear()
  commandHandlers.clear()
  commandDefs.clear()
  previewRenderers.clear()
  previewKinds.clear()
  previewerDecls.clear()
  pluginStatusItems.length = 0
}