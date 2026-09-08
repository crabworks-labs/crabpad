/**
 * 预览门控（单一事实源；内置格式插件化后收敛为插件预览器唯一通道）：
 * previewKind = 'plugin'——插件预览器（语言 id 或 .ext 匹配器，渲染函数可异步）命中；
 * null = 无预览。渲染实现已搬入系统插件（markdown→crabpad-lang-markdown，svg→crabpad-lang-svg）。
 */

import type { DocTab } from './stores/documents'
import { pluginPreviewerFor } from './plugins/registry'

export type PreviewKind = 'plugin'

export function previewKind(tab: DocTab | null): PreviewKind | null {
  if (tab === null) return null
  return pluginPreviewerFor({ path: tab.path, languageId: tab.model.getLanguageId() }) !== null ? 'plugin' : null
}
