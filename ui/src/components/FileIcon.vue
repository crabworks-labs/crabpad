<script setup lang="ts">
/** 文件类型图标：文件名 → Lucide 线条 SVG + 类型色（与标签栏/预览按钮的
 * Lucide 图标同风格，stroke=currentColor、颜色 inline 注入深浅主题通用）。
 * 扩展名覆盖与 monaco.ts LANG_BY_EXT 支持集呼应（json/jsonc/xml/svg 等），
 * 未知扩展名回退默认文件图标（中性灰）。使用处：工作区树（替代统一圆点）
 * 与标签栏（干净标签显示类型图标，脏标签仍显示珊瑚色脏点）。
 * 路径取自 lucide-static v1.39（ISC）；markdown 无官方图标，按标准 logo 手绘。 */

import { computed, ref } from 'vue'
import { pluginIconByExt } from '../plugins/registry'

/** glyph key → SVG 内部标记（24 viewBox，stroke 2 圆角，与 Lucide 一致） */
const GLYPHS: Readonly<Record<string, string>> = {
  file:
    '<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/>',
  fileText:
    '<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>',
  fileCode:
    '<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="M10 12.5 8 15l2 2.5"/><path d="m14 12.5 2 2.5-2 2.5"/>',
  braces:
    '<path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1"/><path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.1.9-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1"/>',
  markdown:
    '<rect width="20" height="16" x="2" y="4" rx="2"/><path d="M7 15v-6l3 3 3-3v6"/><path d="M17 9v5"/><path d="m15 12 2 2 2-2"/>',
  database:
    '<ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5V19A9 3 0 0 0 21 19V5"/><path d="M3 12A9 3 0 0 0 21 12"/>',
  codeXml:
    '<path d="m18 16 4-4-4-4"/><path d="m6 8-4 4 4 4"/><path d="m14.5 4-5 16"/>',
  penTool:
    '<path d="M15.707 21.293a1 1 0 0 1-1.414 0l-1.586-1.586a1 1 0 0 1 0-1.414l5.586-5.586a1 1 0 0 1 1.414 0l1.586 1.586a1 1 0 0 1 0 1.414z"/><path d="m18 13-1.375-6.874a1 1 0 0 0-.746-.776L3.235 2.028a1 1 0 0 0-1.207 1.207L5.35 15.879a1 1 0 0 0 .776.746L13 18"/><path d="m2.3 2.3 7.286 7.286"/><circle cx="11" cy="11" r="2"/>',
  listTree:
    '<path d="M8 5h13"/><path d="M13 12h8"/><path d="M13 19h8"/><path d="M3 10a2 2 0 0 0 2 2h3"/><path d="M3 5v12a2 2 0 0 0 2 2h3"/>',
  settings2:
    '<path d="M14 17H5"/><path d="M19 7h-9"/><circle cx="17" cy="17" r="3"/><circle cx="7" cy="7" r="3"/>',
  terminal:
    '<path d="M12 19h8"/><path d="m4 17 6-6-6-6"/>',
  code:
    '<path d="m16 18 6-6-6-6"/><path d="m8 6-6 6 6 6"/>',
  coffee:
    '<path d="M10 2v2"/><path d="M14 2v2"/><path d="M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1"/><path d="M6 2v2"/>',
  settings:
    '<path d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915"/><circle cx="12" cy="12" r="3"/>',
  moon:
    '<path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401"/>',
}

/** 扩展名 → [glyph, 类型色]（One Dark 系中等饱和度，深浅主题均可读；
 * 色相近的类别靠 glyph 区分，如 html/java 同橙、ts/ps1 同蓝） */
const BY_EXT: Readonly<Record<string, [string, string]>> = {
  json: ['braces', '#e5c07b'],
  jsonc: ['braces', '#e5c07b'],
  md: ['markdown', '#56b6c2'],
  markdown: ['markdown', '#56b6c2'],
  sql: ['database', '#e06c75'],
  xml: ['codeXml', '#d19a66'],
  svg: ['penTool', '#e8b339'],
  yaml: ['listTree', '#61afef'],
  yml: ['listTree', '#61afef'],
  ini: ['settings2', '#6d8086'],
  bat: ['terminal', '#6d8086'],
  cmd: ['terminal', '#6d8086'],
  ps1: ['terminal', '#61afef'],
  sh: ['terminal', '#89d185'],
  log: ['fileText', '#6d8086'],
  txt: ['fileText', '#6d8086'],
  css: ['fileCode', '#61afef'],
  js: ['fileCode', '#e5c07b'],
  ts: ['fileCode', '#61afef'],
  html: ['code', '#cc7832'],
  htm: ['code', '#cc7832'],
  c: ['fileCode', '#56b6c2'],
  cpp: ['fileCode', '#56b6c2'],
  h: ['fileCode', '#56b6c2'],
  hpp: ['fileCode', '#56b6c2'],
  java: ['coffee', '#cc7832'],
  py: ['fileCode', '#98c379'],
  rs: ['settings', '#dea584'],
  go: ['code', '#56b6c2'],
  cs: ['fileCode', '#a074c4'],
  php: ['fileCode', '#8892bf'],
  lua: ['moon', '#7f73d3'],
}

/** 默认：未知扩展名（含无扩展名，如 README、.gitignore） */
const DEFAULT_GLYPH: [string, string] = ['file', '#6d8086']

const props = withDefaults(defineProps<{ name: string; size?: number }>(), { size: 14 })

/** 自备 SVG 加载失败的扩展名集合（Set 不可变重建触发响应式，回退默认图标） */
const imgError = ref(new Set<string>())

const glyph = computed(() => {
  // 无 '.' 时 lastIndexOf 返回 -1 → slice(0) = 整名，查表不中走默认
  // 插件贡献在内置表之后查询（glyph='file:x.svg' 走自备 SVG img 分支）
  const ext = props.name.slice(props.name.lastIndexOf('.') + 1).toLowerCase()
  const builtin = BY_EXT[ext]
  if (builtin !== undefined) {
    return { svg: GLYPHS[builtin[0]], color: builtin[1], svgUrl: '' }
  }
  const plugin = pluginIconByExt(ext)
  if (plugin !== undefined && !imgError.value.has(ext)) {
    if (plugin.glyph.startsWith('file:')) {
      return { svg: '', color: plugin.color, svgUrl: plugin.glyph.slice(5) }
    }
    const svg = GLYPHS[plugin.glyph]
    if (svg !== undefined) return { svg, color: plugin.color, svgUrl: '' }
  }
  return { svg: GLYPHS[DEFAULT_GLYPH[0]], color: DEFAULT_GLYPH[1], svgUrl: '' }
})

/** 自备 SVG img 加载失败：记扩展名（回退默认图标，响应式触发重算） */
function onImgError(): void {
  const ext = props.name.slice(props.name.lastIndexOf('.') + 1).toLowerCase()
  imgError.value = new Set(imgError.value).add(ext)
}
</script>

<template>
  <!-- 插件自备 SVG 图标（file:x.svg → img 引用插件磁盘资源；失败回退内置默认） -->
  <img
    v-if="glyph.svgUrl !== ''"
    :src="glyph.svgUrl"
    :width="size"
    :height="size"
    :style="{ color: glyph.color }"
    alt=""
    class="file-icon"
    @error="onImgError"
  />
  <svg
    v-else
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    :style="{ color: glyph.color }"
    aria-hidden="true"
    class="file-icon"
    v-html="glyph.svg"
  />
</template>
